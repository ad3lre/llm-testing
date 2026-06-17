import { Component, Show, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import { api, type LlmPerfStats } from "./api";
import { chatModelLabel } from "./models";

const POLL_IDLE_MS = 2000;
const POLL_ACTIVE_MS = 400;
const LLM_STATS_UPDATED = "luma:llm-stats";

function formatTps(tps: number | null | undefined, active: boolean): string {
  if (tps == null) return active ? "0.0" : "—";
  if (!Number.isFinite(tps)) return "—";
  return tps.toFixed(1);
}

function formatMs(ms: number | null | undefined): string {
  if (ms == null) return "—";
  return `${ms} ms`;
}

function formatTokens(n: number): string {
  return String(n);
}

export const LlmMonitor: Component = () => {
  const [stats, setStats] = createSignal<LlmPerfStats | null>(null);
  const [error, setError] = createSignal("");

  const generating = createMemo(() => stats()?.status === "generating");

  onMount(() => {
    let active = true;
    let timer: number | undefined;

    const poll = async () => {
      try {
        const r = await api.chatStats();
        if (!active) return;
        setStats(r.llm);
        setError("");
        const interval =
          r.llm.status === "generating" ? POLL_ACTIVE_MS : POLL_IDLE_MS;
        if (active) {
          timer = window.setTimeout(() => void poll(), interval);
        }
      } catch (e) {
        if (!active) return;
        setError(String(e));
        if (active) {
          timer = window.setTimeout(() => void poll(), POLL_IDLE_MS);
        }
      }
    };

    const onUpdate = (ev: Event) => {
      const detail = (ev as CustomEvent<LlmPerfStats>).detail;
      if (detail) setStats(detail);
    };

    void poll();
    window.addEventListener(LLM_STATS_UPDATED, onUpdate);
    onCleanup(() => {
      active = false;
      if (timer !== undefined) window.clearTimeout(timer);
      window.removeEventListener(LLM_STATS_UPDATED, onUpdate);
    });
  });

  return (
    <div class="llm-monitor compact">
      <div class="llm-monitor-head">
        <span class={`system-pulse ${generating() ? "busy" : "idle"}`} aria-hidden="true" />
        <span class="llm-monitor-label">{generating() ? "Generating" : "LLM idle"}</span>
      </div>

      <Show when={error()}>
        <div class="muted system-error">{error()}</div>
      </Show>

      <Show when={stats()}>
        {(s) => (
          <div class="llm-monitor-grid">
            <div class="llm-stat">
              <span class="label">Speed</span>
              <span class="value">
                {formatTps(s().tokens_per_sec, generating())} tok/s
              </span>
            </div>
            <div class="llm-stat">
              <span class="label">TTFT</span>
              <span class="value">{formatMs(s().first_token_ms)}</span>
            </div>
            <div class="llm-stat">
              <span class="label">Out</span>
              <span class="value">{formatTokens(s().tokens_out)} tok</span>
            </div>
            <div class="llm-stat">
              <span class="label">Total</span>
              <span class="value">{formatMs(s().total_ms)}</span>
            </div>
            <Show when={s().prompt_tokens != null}>
              <div class="llm-stat">
                <span class="label">Prompt</span>
                <span class="value">{formatTokens(s().prompt_tokens!)} tok</span>
              </div>
            </Show>
            <Show when={s().model && generating()}>
              <div class="llm-model muted">{chatModelLabel(s().model!)}</div>
            </Show>
          </div>
        )}
      </Show>
    </div>
  );
};
