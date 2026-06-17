import { Component, For, Show, createResource } from "solid-js";
import { useParams, A } from "@solidjs/router";
import { api, type CallMetrics } from "../api";
import { Markdown } from "../Markdown";

function metricCell(value: number | null, target: number) {
  if (value == null) return <span class="muted">—</span>;
  return <span class={`value ${value <= target ? "good" : "bad"}`}>{value} ms</span>;
}

export const CallDetail: Component = () => {
  const params = useParams();
  const id = () => params.id ?? "";
  const [data] = createResource(id, api.getCall);

  return (
    <>
      <A href="/" class="muted">
        ← back
      </A>
      <h1>Call {id().slice(0, 8)}</h1>

      <Show when={data()} fallback={<div class="muted">Loading…</div>}>
        {(d) => (
          <>
            <div class="card">
              <div class="row" style={{ gap: "24px" }}>
                <div>
                  <div class="muted">Mode</div>
                  <div>{d().call.mode}</div>
                </div>
                <div>
                  <div class="muted">Status</div>
                  <span class={`badge ${d().call.status}`}>{d().call.status}</span>
                </div>
                <div>
                  <div class="muted">Started</div>
                  <div>{new Date(d().call.started_at).toLocaleString()}</div>
                </div>
              </div>
            </div>

            <h2>Transcript</h2>
            <div class="card">
              <For each={d().turns} fallback={<div class="muted">No turns.</div>}>
                {(t) => (
                  <div class={`bubble ${t.role}`}>
                    <div class="role">{t.role}</div>
                    <Show when={t.role === "assistant"} fallback={t.text}>
                      <Markdown content={t.text} />
                    </Show>
                  </div>
                )}
              </For>
            </div>

            <h2>Latency metrics</h2>
            <div class="card">
              <table>
                <thead>
                  <tr>
                    <th>VAD end</th>
                    <th>ASR</th>
                    <th>LLM 1st token</th>
                    <th>TTS 1st chunk</th>
                    <th>Playback</th>
                    <th>Total</th>
                  </tr>
                </thead>
                <tbody>
                  <For
                    each={d().metrics}
                    fallback={
                      <tr>
                        <td colspan="6" class="muted">
                          No metrics recorded.
                        </td>
                      </tr>
                    }
                  >
                    {(m: CallMetrics) => (
                      <tr>
                        <td>{metricCell(m.vad_end_ms, 200)}</td>
                        <td>{metricCell(m.asr_complete_ms, 300)}</td>
                        <td>{metricCell(m.llm_first_token_ms, 500)}</td>
                        <td>{metricCell(m.tts_first_chunk_ms, 200)}</td>
                        <td>{metricCell(m.playback_start_ms, 1000)}</td>
                        <td>{metricCell(m.total_turn_ms, 1000)}</td>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
            </div>
          </>
        )}
      </Show>
    </>
  );
};
