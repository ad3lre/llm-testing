import { Component, Show, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import { api, type SystemStats } from "./api";

const POLL_MS = 1500;

function pctClass(pct: number): string {
  if (pct >= 85) return "bad";
  if (pct >= 60) return "warn";
  return "good";
}

function formatMb(used: number, total: number): string {
  if (total <= 0) return "—";
  return `${used.toLocaleString()} / ${total.toLocaleString()} MB`;
}

export const SystemMonitor: Component<{ compact?: boolean }> = (props) => {
  const [stats, setStats] = createSignal<SystemStats | null>(null);
  const [error, setError] = createSignal("");

  const headline = createMemo(() => stats()?.load_label ?? "Reading host stats…");

  const headlineClass = createMemo(() => {
    const s = stats();
    if (!s) return "";
    const gpu = s.gpu?.util_pct ?? 0;
    if (gpu >= 85 || s.cpu_pct >= 90 || s.ram_pct >= 92) return "heavy";
    if (gpu >= 55 || s.cpu_pct >= 70 || s.ram_pct >= 80) return "busy";
    if (gpu >= 20 || s.cpu_pct >= 35) return "warm";
    return "idle";
  });

  onMount(() => {
    let active = true;

    const poll = async () => {
      try {
        const s = await api.systemStats();
        if (!active) return;
        setStats(s);
        setError("");
      } catch (e) {
        if (!active) return;
        setError(String(e));
      }
    };

    void poll();
    const id = window.setInterval(() => void poll(), POLL_MS);
    onCleanup(() => {
      active = false;
      window.clearInterval(id);
    });
  });

  return (
    <div class={props.compact ? "system-monitor compact" : "card system-monitor"}>
      <div class="system-headline">
        <span class={`system-pulse ${headlineClass()}`} aria-hidden="true" />
        <span class={`system-label ${headlineClass()}`}>{headline()}</span>
      </div>

      <Show when={error()}>
        <div class="muted system-error">{error()}</div>
      </Show>

      <Show when={stats()}>
        {(s) => (
          <div class="system-grid">
            <div class="system-stat">
              <div class="system-stat-top">
                <span class="label">CPU</span>
                <span class={`value ${pctClass(s().cpu_pct)}`}>{s().cpu_pct.toFixed(0)}%</span>
              </div>
              <div class="stat-bar">
                <div
                  class={`stat-bar-fill ${pctClass(s().cpu_pct)}`}
                  style={{ width: `${Math.min(100, s().cpu_pct)}%` }}
                />
              </div>
            </div>

            <div class="system-stat">
              <div class="system-stat-top">
                <span class="label">RAM</span>
                <span class={`value ${pctClass(s().ram_pct)}`}>{s().ram_pct.toFixed(0)}%</span>
              </div>
              <div class="stat-bar">
                <div
                  class={`stat-bar-fill ${pctClass(s().ram_pct)}`}
                  style={{ width: `${Math.min(100, s().ram_pct)}%` }}
                />
              </div>
              <div class="system-detail">{formatMb(s().ram_used_mb, s().ram_total_mb)}</div>
            </div>

            <Show
              when={s().gpu}
              fallback={
                <div class="system-stat">
                  <div class="system-stat-top">
                    <span class="label">GPU</span>
                    <span class="value muted">n/a</span>
                  </div>
                  <div class="system-detail">No NVIDIA metrics (nvidia-smi unavailable)</div>
                </div>
              }
            >
              {(gpu) => (
                <div class="system-stat">
                  <div class="system-stat-top">
                    <span class="label">GPU</span>
                    <span class={`value ${pctClass(gpu().util_pct)}`}>
                      {gpu().util_pct.toFixed(0)}%
                    </span>
                  </div>
                  <div class="stat-bar">
                    <div
                      class={`stat-bar-fill ${pctClass(gpu().util_pct)}`}
                      style={{ width: `${Math.min(100, gpu().util_pct)}%` }}
                    />
                  </div>
                  <div class="system-detail">
                    VRAM {formatMb(gpu().vram_used_mb, gpu().vram_total_mb)}
                    <Show when={gpu().temp_c}>
                      {(t) => <> · {t().toFixed(0)}°C</>}
                    </Show>
                    <Show when={gpu().power_w}>
                      {(p) => <> · {p().toFixed(0)} W</>}
                    </Show>
                  </div>
                  <div class="system-detail muted">{gpu().name}</div>
                </div>
              )}
            </Show>
          </div>
        )}
      </Show>
    </div>
  );
};
