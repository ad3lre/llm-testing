//! Luma API server: REST + WebSocket + health checks + admin event stream.

mod chat;
mod error;
mod llm_perf;
mod ollama_stream;
mod routes;
mod state;
mod system;
mod voice_config;
mod ws;

use std::net::SocketAddr;

use axum::routing::{get, post, put};
use axum::Router;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use luma_store::Store;

use crate::state::AppState;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_tracing();
    load_env();

    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://luma:luma@localhost:5432/luma".into());

    // Lazy connect so the server boots even if Postgres is not up yet.
    let store = Store::connect_lazy(&database_url)?;

    if env_bool("LUMA_AUTO_MIGRATE", true) {
        match store.migrate().await {
            Ok(_) => tracing::info!("migrations applied"),
            Err(e) => tracing::warn!(error = %e, "could not apply migrations (is Postgres up?)"),
        }
    }

    let state = AppState::build(store).await;
    let app = build_router(state);

    let host = std::env::var("LUMA_API_HOST").unwrap_or_else(|_| "0.0.0.0".into());
    let port: u16 = std::env::var("LUMA_API_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    let addr: SocketAddr = format!("{host}:{port}").parse()?;

    tracing::info!(%addr, "luma-api listening");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

fn build_router(state: AppState) -> Router {
    Router::new()
        // health
        .route("/health", get(routes::health))
        .route("/ready", get(routes::ready))
        // simulated calls
        .route("/sim/calls", post(routes::sim_create))
        .route("/sim/calls/{id}/audio", get(ws::live_audio))
        // calls / turns / metrics
        .route("/api/calls", get(routes::list_calls))
        .route("/api/calls/{id}", get(routes::get_call))
        // settings
        .route("/api/settings", get(routes::list_settings))
        .route("/api/settings/{key}", put(routes::set_setting))
        // benchmarks
        .route("/api/benchmarks", get(routes::list_benchmarks))
        .route("/api/voice-config", get(routes::get_voice_config).put(routes::put_voice_config))
        .route("/api/system", get(routes::system_stats))
        // text chat
        .route("/api/chat/models", get(chat::list_models))
        .route("/api/chat/stats", get(chat::chat_stats))
        .route("/api/chat/select-model", post(chat::select_model))
        .route("/api/chat/sessions", get(chat::list_sessions))
        .route("/api/chat/sessions/{id}", get(chat::get_session).delete(chat::delete_session))
        .route("/api/chat", post(chat::chat_stream))
        // admin event stream
        .route("/admin/events", get(routes::admin_events))
        .layer(TraceLayer::new_for_http())
        .layer(CorsLayer::permissive())
        .with_state(state)
}

/// Load `.env` from the repository root, then optional overrides from cwd.
fn load_env() {
    // `CARGO_MANIFEST_DIR` = backend/crates/luma-api → repo root is 3 levels up.
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Some(repo_root) = manifest.ancestors().nth(3) {
        let env_path = repo_root.join(".env");
        match dotenvy::from_path_override(&env_path) {
            Ok(()) => tracing::debug!(path = %env_path.display(), "loaded environment"),
            Err(e) => tracing::warn!(path = %env_path.display(), error = %e, "could not load .env"),
        }
    }
    dotenvy::dotenv().ok();
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("luma_api=debug,luma_core=debug,info"));
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer())
        .init();
}

fn env_bool(key: &str, default: bool) -> bool {
    std::env::var(key)
        .ok()
        .map(|v| matches!(v.to_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(default)
}
