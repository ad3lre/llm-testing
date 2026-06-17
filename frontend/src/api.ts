// Thin client for the Luma backend API.

export interface Call {
  id: string;
  mode: string;
  status: string;
  started_at: string;
  ended_at: string | null;
}

export interface Turn {
  id: string;
  call_id: string;
  role: string;
  text: string;
  audio_ref: string | null;
  latency_ms: number | null;
  created_at: string;
}

export interface CallMetrics {
  id: string;
  call_id: string;
  turn_id: string | null;
  vad_end_ms: number | null;
  asr_complete_ms: number | null;
  llm_first_token_ms: number | null;
  tts_first_chunk_ms: number | null;
  playback_start_ms: number | null;
  total_turn_ms: number | null;
}

export interface Setting {
  key: string;
  value_json: unknown;
}

export interface GpuStats {
  util_pct: number;
  vram_used_mb: number;
  vram_total_mb: number;
  vram_pct: number;
  temp_c: number | null;
  power_w: number | null;
  name: string;
}

export interface VoiceConfig {
  locale: string;
  asr_language: string;
  tts_engine: string;
  tts_language: string;
  system_prompt: string;
  reference_wav: string | null;
  temperature: number;
  top_p: number;
  repetition_penalty: number;
  cfg_weight: number;
  exaggeration: number;
}

export interface LlmPerfStats {
  status: string;
  model: string | null;
  first_token_ms: number | null;
  tokens_out: number;
  prompt_tokens: number | null;
  tokens_per_sec: number | null;
  total_ms: number | null;
  sampled_at: string;
}

export interface ChatSession {
  id: string;
  title: string | null;
  model: string | null;
  started_at: string;
  updated_at: string;
  preview: string | null;
}

export interface ChatSessionDetail {
  session: {
    id: string;
    mode: string;
    status: string;
    title: string | null;
    model: string | null;
    started_at: string;
    updated_at: string;
  };
  messages: Array<{
    role: string;
    content: string;
    created_at: string;
  }>;
}

export interface ChatMessage {
  role: "user" | "assistant" | "system";
  content: string;
}

export interface ChatModel {
  name: string;
  size_gb: number | null;
}

export interface SystemStats {
  cpu_pct: number;
  ram_used_mb: number;
  ram_total_mb: number;
  ram_pct: number;
  load_label: string;
  gpu: GpuStats | null;
  sampled_at: string;
}

async function getJson<T>(url: string): Promise<T> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
  return res.json();
}

export const api = {
  health: () => getJson<{ status: string }>("/health"),
  ready: () => getJson<{ status: string; db: string }>("/ready"),
  listCalls: () => getJson<{ calls: Call[] }>("/api/calls"),
  getCall: (id: string) =>
    getJson<{ call: Call; turns: Turn[]; metrics: CallMetrics[] }>(`/api/calls/${id}`),
  listSettings: () => getJson<{ settings: Setting[] }>("/api/settings"),
  setSetting: async (key: string, value: unknown) => {
    const res = await fetch(`/api/settings/${encodeURIComponent(key)}`, {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(value),
    });
    if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
    return res.json();
  },
  systemStats: () => getJson<SystemStats>("/api/system"),
  getVoiceConfig: () => getJson<{ config: VoiceConfig }>("/api/voice-config"),
  setVoiceConfig: async (config: VoiceConfig) => {
    const res = await fetch("/api/voice-config", {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(config),
    });
    if (!res.ok) throw new Error(`${res.status} ${await res.text()}`);
    return res.json() as Promise<{ config: VoiceConfig }>;
  },
  listChatModels: () =>
    getJson<{ models: ChatModel[]; default: string }>("/api/chat/models"),
  chatStats: () => getJson<{ llm: LlmPerfStats }>("/api/chat/stats"),
  selectChatModel: async (model: string) => {
    const res = await fetch("/api/chat/select-model", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ model }),
    });
    if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
    return res.json() as Promise<{ model: string; active_only: boolean }>;
  },
  listChatSessions: () => getJson<{ sessions: ChatSession[] }>("/api/chat/sessions"),
  getChatSession: (id: string) => getJson<ChatSessionDetail>(`/api/chat/sessions/${id}`),
  deleteChatSession: async (id: string) => {
    const res = await fetch(`/api/chat/sessions/${id}`, { method: "DELETE" });
    if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
    return res.json();
  },
  uploadSimWav: async (file: File) => {
    const form = new FormData();
    form.append("file", file);
    const res = await fetch("/sim/calls", { method: "POST", body: form });
    if (!res.ok) throw new Error(`${res.status} ${await res.text()}`);
    return res.json();
  },
};

/** Stream a chat completion; returns the session id when the stream finishes. */
export async function streamChat(
  message: string,
  model: string,
  sessionId: string | null,
  onDelta: (text: string) => void,
  onSessionId?: (id: string) => void,
  webAccess = false,
): Promise<string | null> {
  const res = await fetch("/api/chat", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      message,
      model,
      session_id: sessionId ?? undefined,
      web_access: webAccess || undefined,
    }),
  });
  if (!res.ok) {
    const text = await res.text();
    throw new Error(text || `${res.status} ${res.statusText}`);
  }
  if (!res.body) throw new Error("no response body");

  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  let resolvedSessionId: string | null = sessionId;

  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    const lines = buffer.split("\n");
    buffer = lines.pop() ?? "";

    for (const line of lines) {
      const trimmed = line.trim();
      if (!trimmed.startsWith("data:")) continue;
      const payload = trimmed.slice(5).trim();
      if (!payload || payload === "[DONE]") continue;
      try {
        const data = JSON.parse(payload) as {
          content?: string;
          error?: string;
          session_id?: string;
          web_search?: boolean;
          web_results?: boolean;
          stats?: LlmPerfStats;
          model?: string;
          first_token_ms?: number;
          tokens_out?: number;
          prompt_tokens?: number;
          tokens_per_sec?: number;
          total_ms?: number;
        };
        if (data.error) throw new Error(data.error);
        if (data.session_id) {
          resolvedSessionId = data.session_id;
          onSessionId?.(data.session_id);
        }
        if (data.content) onDelta(data.content);
        if (data.stats) {
          window.dispatchEvent(
            new CustomEvent("luma:llm-stats", { detail: data.stats }),
          );
        } else if (data.tokens_out != null || data.first_token_ms != null) {
          window.dispatchEvent(
            new CustomEvent("luma:llm-stats", {
              detail: {
                status: "idle",
                model: data.model ?? model,
                first_token_ms: data.first_token_ms ?? null,
                tokens_out: data.tokens_out ?? 0,
                prompt_tokens: data.prompt_tokens ?? null,
                tokens_per_sec: data.tokens_per_sec ?? null,
                total_ms: data.total_ms ?? null,
                sampled_at: new Date().toISOString(),
              },
            }),
          );
        }
      } catch (e) {
        if (e instanceof SyntaxError) continue;
        throw e;
      }
    }
  }

  return resolvedSessionId;
}
