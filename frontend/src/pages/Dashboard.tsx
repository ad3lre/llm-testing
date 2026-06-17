import { Component, For, Show, createSignal, onCleanup, onMount } from "solid-js";
import { A } from "@solidjs/router";
import { api, type Call } from "../api";
import { Markdown } from "../Markdown";
import {
  LiveCallSession,
  type LiveCallStatus,
  type TurnLatency,
  type TurnMessage,
} from "../liveCall";

interface ChatTurn {
  role: "user" | "assistant";
  text: string;
}

const CALLS_PREVIEW = 3;

const STATUS_LABEL: Record<LiveCallStatus, string> = {
  idle: "Ready",
  connecting: "Connecting…",
  listening: "Listening — speak naturally",
  transcribing: "Transcribing…",
  processing: "Thinking…",
  speaking: "Speaking…",
  error: "Error",
};

export const Dashboard: Component = () => {
  const [calls, setCalls] = createSignal<Call[]>([]);
  const [events, setEvents] = createSignal<string[]>([]);
  const [callStatus, setCallStatus] = createSignal<LiveCallStatus>("idle");
  const [error, setError] = createSignal("");
  const [chat, setChat] = createSignal<ChatTurn[]>([]);
  const [callId, setCallId] = createSignal<string | null>(null);
  const [lastLatency, setLastLatency] = createSignal<TurnLatency | null>(null);
  const [micOn, setMicOn] = createSignal(true);
  const [callsExpanded, setCallsExpanded] = createSignal(false);

  const visibleCalls = () => {
    const all = calls();
    if (callsExpanded() || all.length <= CALLS_PREVIEW) return all;
    return all.slice(0, CALLS_PREVIEW);
  };

  const hiddenCalls = () => Math.max(0, calls().length - CALLS_PREVIEW);

  let session: LiveCallSession | null = null;

  const refresh = async () => {
    try {
      const r = await api.listCalls();
      setCalls(r.calls);
    } catch (e) {
      console.error(e);
    }
  };

  onMount(() => {
    refresh();
    const es = new EventSource("/admin/events");
    es.onmessage = (ev) => {
      setEvents((prev) => [ev.data, ...prev].slice(0, 50));
      refresh();
    };
    onCleanup(() => {
      es.close();
      session?.stop();
    });
  });

  const inCall = () => callStatus() !== "idle" && callStatus() !== "error";

  const startCall = async () => {
    session?.stop();
    session = null;
    setError("");
    setChat([]);
    setCallId(null);
    setLastLatency(null);
    setMicOn(true);

    session = new LiveCallSession({
      onStatus: (s) => {
        setCallStatus(s);
        if (s === "processing") {
          // status flips when server starts a turn (after VAD end-of-speech)
        }
      },
      onTurn: (turn: TurnMessage) => {
        if (!turn.transcript && !turn.response) return;
        if (turn.latency) setLastLatency(turn.latency);
        const next: ChatTurn[] = [];
        if (turn.transcript) next.push({ role: "user", text: turn.transcript });
        if (turn.response) next.push({ role: "assistant", text: turn.response });
        if (next.length > 0) setChat((prev) => [...prev, ...next]);
      },
      onError: (msg) => setError(msg),
      onCallId: (id) => setCallId(id),
      onMicEnabled: (enabled) => setMicOn(enabled),
    });

    try {
      await session.start();
    } catch (e) {
      session?.stop("error");
      session = null;
      setError(String(e));
      setCallStatus("error");
    }
  };

  const endCall = () => {
    session?.stop();
    session = null;
    setCallStatus("idle");
    setMicOn(true);
    refresh();
  };

  const toggleMic = () => {
    const next = !micOn();
    setMicOn(next);
    session?.setMicEnabled(next);
  };

  const statusLabel = () => {
    if (inCall() && !micOn()) return "Mic off";
    return STATUS_LABEL[callStatus()];
  };

  return (
    <>
      <h1>Voice</h1>

      <h2>Simulated call</h2>
      <div class="card call-panel">
        <p class="muted call-hint">
          Talk to Luma through your microphone — no phone line, no file upload. Pause briefly
          when you finish speaking so the system knows you're done.
        </p>

        <div class="row call-controls">
          <Show
            when={inCall()}
            fallback={
              <button class="call-btn start" onClick={startCall}>
                Start call
              </button>
            }
          >
            <button class="call-btn end" onClick={endCall}>
              End call
            </button>
            <button
              type="button"
              class={`call-btn mic-toggle ${micOn() ? "on" : "off"}`}
              onClick={toggleMic}
              aria-pressed={!micOn()}
              title={micOn() ? "Turn microphone off" : "Turn microphone on"}
            >
              {micOn() ? "Mic on" : "Mic off"}
            </button>
          </Show>
          <span
            class={`call-status ${callStatus()}${inCall() && !micOn() ? " mic-muted" : ""}`}
          >
            {statusLabel()}
          </span>
          <Show when={lastLatency()?.playback_start_ms}>
            {(ms) => (
              <span class={`latency-pill ${ms() <= 1000 ? "good" : "bad"}`} title="Server: speech end → first audio chunk">
                first audio {ms()} ms
              </span>
            )}
          </Show>
          <Show when={callId()}>
            {(id) => (
              <A href={`/calls/${id()}`} class="muted">
                view details
              </A>
            )}
          </Show>
        </div>

        <Show when={lastLatency()}>
          {(lat) => (
            <div class="latency-breakdown muted">
              ASR {lat().asr_complete_ms ?? "—"} ms · LLM {lat().llm_first_token_ms ?? "—"} ms · TTS{" "}
              {lat().tts_first_chunk_ms ?? "—"} ms · total {lat().total_turn_ms ?? "—"} ms
            </div>
          )}
        </Show>

        <Show when={error()}>
          <div class="call-error">{error()}</div>
        </Show>

        <Show when={chat().length > 0}>
          <div class="call-transcript">
            <For each={chat()}>
              {(turn) => (
                <div class={`bubble ${turn.role}`}>
                  <div class="role">{turn.role}</div>
                  <Show when={turn.role === "assistant"} fallback={turn.text}>
                    <Markdown content={turn.text} />
                  </Show>
                </div>
              )}
            </For>
          </div>
        </Show>
      </div>

      <h2>Recent calls</h2>
      <div class="card">
        <table>
          <thead>
            <tr>
              <th>ID</th>
              <th>Mode</th>
              <th>Status</th>
              <th>Started</th>
            </tr>
          </thead>
          <tbody>
            <For
              each={visibleCalls()}
              fallback={
                <tr>
                  <td colspan="4" class="muted">
                    No calls yet — start a simulated call above.
                  </td>
                </tr>
              }
            >
              {(c) => (
                <tr>
                  <td>
                    <A href={`/calls/${c.id}`}>{c.id.slice(0, 8)}</A>
                  </td>
                  <td>{c.mode}</td>
                  <td>
                    <span class={`badge ${c.status}`}>{c.status}</span>
                  </td>
                  <td class="muted">{new Date(c.started_at).toLocaleString()}</td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
        <Show when={hiddenCalls() > 0}>
          <button
            type="button"
            class="secondary calls-more"
            onClick={() => setCallsExpanded((v) => !v)}
          >
            {callsExpanded() ? "See less" : `See more (${hiddenCalls()})`}
          </button>
        </Show>
      </div>

      <h2>Live events</h2>
      <div class="card">
        <For each={events()} fallback={<div class="muted">Listening for admin events…</div>}>
          {(ev) => (
            <div class="muted" style={{ "font-family": "ui-monospace, monospace", "font-size": "12px" }}>
              {ev}
            </div>
          )}
        </For>
      </div>
    </>
  );
};
