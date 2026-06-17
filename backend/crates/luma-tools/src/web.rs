//! Web search and page extraction via the Tavily API.

use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use serde::Deserialize;

const TAVILY_SEARCH_URL: &str = "https://api.tavily.com/search";
const TAVILY_EXTRACT_URL: &str = "https://api.tavily.com/extract";
const MAX_CONTEXT_CHARS: usize = 32_000;
const MAX_EXTRACT_CHARS: usize = 8_000;
const SEARCH_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Deserialize)]
struct TavilySearchResult {
    title: String,
    url: String,
    content: String,
    score: f64,
}

#[derive(Debug, Deserialize)]
struct TavilySearchResponse {
    answer: Option<String>,
    results: Vec<TavilySearchResult>,
}

#[derive(Debug, Deserialize)]
struct TavilyExtractResult {
    #[serde(rename = "url")]
    _url: String,
    raw_content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TavilyExtractResponse {
    results: Vec<TavilyExtractResult>,
}

fn tavily_api_key() -> Result<String, String> {
    match std::env::var("TAVILY_API_KEY") {
        Ok(key) if !key.trim().is_empty() => Ok(key.trim().to_string()),
        _ => Err("TAVILY_API_KEY not set".into()),
    }
}

fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(SEARCH_TIMEOUT)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

fn tavily_headers(api_key: &str) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(
        USER_AGENT,
        HeaderValue::from_static("Luma/1.0 (+https://github.com/luma)"),
    );
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {api_key}"))
            .map_err(|e| format!("invalid TAVILY_API_KEY: {e}"))?,
    );
    Ok(headers)
}

fn build_search_query(user_text: &str) -> String {
    let mut q = user_text.trim().to_string();
    if q.is_empty() {
        return q;
    }

    let urls_to_strip: Vec<String> = q
        .split_whitespace()
        .filter(|word| word.starts_with("http://") || word.starts_with("https://"))
        .map(|word| word.to_string())
        .collect();
    for url in urls_to_strip {
        q = q.replace(&url, "");
    }
    q = q.split_whitespace().collect::<Vec<_>>().join(" ");

    let lower = q.to_lowercase();
    const PREFIXES: &[&str] = &[
        "can you ",
        "could you ",
        "please ",
        "tell me ",
        "what is the ",
        "what is ",
        "what are the ",
        "what are ",
        "who is ",
        "who are ",
        "how do i ",
        "how do you ",
        "how to ",
        "explain ",
        "search for ",
        "look up ",
        "find ",
    ];
    for prefix in PREFIXES {
        if lower.starts_with(prefix) {
            q = q[prefix.len()..].trim().to_string();
            break;
        }
    }

    if q.len() > 400 {
        q.truncate(400);
        q = q.trim().to_string();
    }
    q
}

fn is_news_query(query: &str) -> bool {
    let lower = query.to_ascii_lowercase();
    ["news", "latest", "today", "breaking", "headline", "recent"]
        .iter()
        .any(|term| lower.contains(term))
}

fn extract_urls(text: &str) -> Vec<String> {
    text.split_whitespace()
        .filter_map(|word| {
            let trimmed = word.trim_matches(|c: char| {
                c == ',' || c == '.' || c == ')' || c == ']' || c == '"' || c == '\''
            });
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                Some(trimmed.to_string())
            } else {
                None
            }
        })
        .collect()
}

async fn search_tavily(query: &str, api_key: &str) -> Result<TavilySearchResponse, String> {
    let client = http_client();
    let topic = if is_news_query(query) { "news" } else { "general" };
    let body = serde_json::json!({
        "query": query,
        "search_depth": "advanced",
        "max_results": 10,
        "include_answer": "basic",
        "topic": topic,
    });

    let resp = client
        .post(TAVILY_SEARCH_URL)
        .headers(tavily_headers(api_key)?)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("tavily search request failed: {e}"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let detail = resp.text().await.unwrap_or_default();
        return Err(format!("tavily search returned {status}: {detail}"));
    }

    resp.json::<TavilySearchResponse>()
        .await
        .map_err(|e| format!("tavily search parse failed: {e}"))
}

async fn extract_tavily(url: &str, api_key: &str) -> Result<String, String> {
    let client = http_client();
    let body = serde_json::json!({ "urls": [url] });

    let resp = client
        .post(TAVILY_EXTRACT_URL)
        .headers(tavily_headers(api_key)?)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("tavily extract request failed: {e}"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let detail = resp.text().await.unwrap_or_default();
        return Err(format!("tavily extract returned {status}: {detail}"));
    }

    let parsed = resp
        .json::<TavilyExtractResponse>()
        .await
        .map_err(|e| format!("tavily extract parse failed: {e}"))?;

    let text = parsed
        .results
        .into_iter()
        .find_map(|r| r.raw_content)
        .ok_or_else(|| "tavily extract returned no content".to_string())?;

    if text.len() < 40 {
        return Err("extracted page too short".into());
    }
    Ok(text.chars().take(MAX_EXTRACT_CHARS).collect())
}

fn format_search_response(query: &str, response: &TavilySearchResponse) -> String {
    let mut sections = Vec::new();

    if let Some(answer) = response.answer.as_ref().filter(|a| !a.trim().is_empty()) {
        sections.push(format!("Tavily search summary for \"{query}\":\n{answer}"));
    }

    if !response.results.is_empty() {
        let mut block = format!("Web search results for \"{query}\":\n");
        for (i, hit) in response.results.iter().enumerate() {
            block.push_str(&format!(
                "{}. {} (relevance: {:.0}%)\n   URL: {}\n   {}\n",
                i + 1,
                hit.title,
                hit.score * 100.0,
                hit.url,
                hit.content
            ));
        }
        sections.push(block);
    }

    sections.join("\n\n")
}

/// Search the web via Tavily and optionally extract linked pages from the user message.
pub async fn gather_web_context(user_text: &str) -> Result<String, String> {
    let user_text = user_text.trim();
    if user_text.is_empty() {
        return Err("empty query".into());
    }

    let api_key = tavily_api_key()?;
    let search_query = build_search_query(user_text);
    let direct_urls = extract_urls(user_text);

    if search_query.is_empty() && direct_urls.is_empty() {
        return Err("empty query".into());
    }

    let mut sections: Vec<String> = Vec::new();

    if !search_query.is_empty() {
        let response = search_tavily(&search_query, &api_key).await?;
        if response.results.is_empty() && response.answer.as_ref().is_none_or(|a| a.is_empty()) {
            return Err(format!("tavily returned no results for \"{search_query}\""));
        }
        sections.push(format_search_response(&search_query, &response));
    }

    for url in direct_urls {
        match extract_tavily(&url, &api_key).await {
            Ok(text) => sections.push(format!("Content from {url}:\n{text}")),
            Err(e) => tracing::debug!(url = %url, error = %e, "tavily extract failed"),
        }
    }

    if sections.is_empty() {
        return Err("no web results found".into());
    }

    let mut context = sections.join("\n\n");
    if context.len() > MAX_CONTEXT_CHARS {
        context.truncate(MAX_CONTEXT_CHARS);
        context.push_str("\n…[truncated]");
    }
    Ok(context)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_urls_finds_links() {
        let urls = extract_urls("see https://example.com/foo and http://test.org");
        assert_eq!(urls.len(), 2);
        assert!(urls[0].starts_with("https://"));
    }

    #[test]
    fn build_search_query_strips_conversational_prefix() {
        let q = build_search_query("Can you tell me what is Rust programming?");
        assert!(q.contains("Rust"));
        assert!(!q.to_lowercase().starts_with("can you"));
    }

    #[test]
    fn is_news_query_detects_news_terms() {
        assert!(is_news_query("latest AI news"));
        assert!(!is_news_query("what is Rust"));
    }

    #[test]
    fn format_search_response_includes_answer_and_results() {
        let response = TavilySearchResponse {
            answer: Some("Rust is a systems language.".into()),
            results: vec![TavilySearchResult {
                title: "Rust".into(),
                url: "https://rust-lang.org".into(),
                content: "Memory safe systems programming.".into(),
                score: 0.92,
            }],
        };
        let text = format_search_response("Rust programming", &response);
        assert!(text.contains("Tavily search summary"));
        assert!(text.contains("rust-lang.org"));
        assert!(text.contains("92%"));
    }
}
