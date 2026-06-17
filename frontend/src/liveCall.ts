// Browser mic → WebSocket → Luma voice pipeline → speaker playback.

/** Mic capture + uplink (ASR/VAD standard). */
const MIC_RATE = 16_000;
const FRAME_SAMPLES = 320; // 20 ms at 16 kHz
/** Default agent playback rate; overridden by server `ready.tts_sample_rate`. */
const DEFAULT_PLAYBACK_RATE = 24_000;
/** RMS on float32 mic samples; tuned above leaked speaker echo. */
const BARGE_RMS = 0.028;
const BARGE_FRAMES = 4; // ~80 ms at 20 ms/frame after resample

export type LiveCallStatus =
  | "idle"
  | "connecting"
  | "listening"
  | "transcribing"
  | "processing"
  | "speaking"
  | "error";

export interface TurnLatency {
  asr_complete_ms: number | null;
  llm_first_token_ms: number | null;
  tts_first_chunk_ms: number | null;
  playback_start_ms: number | null;
  total_turn_ms: number | null;
}

export interface TurnMessage {
  type: "turn_complete";
  transcript: string;
  response: string;
  barged_in: boolean;
  first_audible_ms: number | null;
  total_turn_ms: number | null;
  latency?: TurnLatency;
}

export interface LiveCallCallbacks {
  onStatus: (status: LiveCallStatus) => void;
  onTurn: (turn: TurnMessage) => void;
  onError: (message: string) => void;
  onCallId?: (callId: string) => void;
  onMicEnabled?: (enabled: boolean) => void;
}

/** Backend origin for dev. Empty = same host as the page (Vite HTTPS proxy). */
function apiOrigin(): string {
  const raw = import.meta.env.VITE_API_ORIGIN as string | undefined;
  const configured = raw?.replace(/\/$/, "") ?? "";
  // A laptop on the LAN cannot reach this machine's loopback address.
  if (
    configured &&
    /localhost|127\.0\.0\.1/i.test(configured) &&
    !/localhost|127\.0\.0\.1/i.test(window.location.hostname)
  ) {
    return "";
  }
  return configured;
}

function wsUrl(): string {
  const id = crypto.randomUUID();
  const base = apiOrigin();
  if (base) {
    const u = new URL(base);
    const proto = u.protocol === "https:" ? "wss:" : "ws:";
    return `${proto}//${u.host}/sim/calls/${id}/audio`;
  }
  const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
  return `${proto}//${window.location.host}/sim/calls/${id}/audio`;
}

async function assertBackendReachable() {
  const healthUrl = apiOrigin() ? `${apiOrigin()}/health` : "/health";
  try {
    const res = await fetch(healthUrl, { signal: AbortSignal.timeout(3000) });
    if (!res.ok) throw new Error(`${res.status}`);
  } catch {
    throw new Error(
      "Backend not reachable on :8080 — start it with: cd backend && cargo run -p luma-api",
    );
  }
}

function floatTo16Bit(float32: Float32Array): Int16Array {
  const out = new Int16Array(float32.length);
  for (let i = 0; i < float32.length; i++) {
    const s = Math.max(-1, Math.min(1, float32[i]));
    out[i] = s < 0 ? s * 0x8000 : s * 0x7fff;
  }
  return out;
}

function resampleLinear(input: Float32Array, fromRate: number, toRate: number): Float32Array {
  if (fromRate === toRate || input.length === 0) return input;
  const ratio = fromRate / toRate;
  const outLen = Math.round(input.length / ratio);
  const out = new Float32Array(outLen);
  for (let i = 0; i < outLen; i++) {
    const src = i * ratio;
    const lo = Math.floor(src);
    const hi = Math.min(lo + 1, input.length - 1);
    const frac = src - lo;
    out[i] = input[lo] * (1 - frac) + input[hi] * frac;
  }
  return out;
}

class PcmPlayer {
  private ctx: AudioContext;
  private sampleRate: number;
  private nextTime = 0;
  private sources: AudioBufferSourceNode[] = [];
  private idleWaiters: Array<() => void> = [];

  constructor(ctx: AudioContext, sampleRate: number) {
    this.ctx = ctx;
    this.sampleRate = sampleRate;
  }

  setSampleRate(rate: number) {
    this.sampleRate = rate;
  }

  /** Immediately stop all scheduled/playing audio (barge-in). */
  stop() {
    for (const src of this.sources) {
      try {
        src.stop();
      } catch {
        // already stopped
      }
      src.disconnect();
    }
    this.sources = [];
    this.nextTime = 0;
    this.notifyIdle();
  }

  enqueue(pcm: Uint8Array) {
    const samples = new Int16Array(
      pcm.buffer.slice(pcm.byteOffset, pcm.byteOffset + pcm.byteLength),
    );
    const floats = new Float32Array(samples.length);
    for (let i = 0; i < samples.length; i++) floats[i] = samples[i] / 32768;

    const buf = this.ctx.createBuffer(1, floats.length, this.sampleRate);
    buf.copyToChannel(floats, 0);

    const src = this.ctx.createBufferSource();
    src.buffer = buf;
    src.connect(this.ctx.destination);

    const now = this.ctx.currentTime;
    if (this.nextTime < now) this.nextTime = now;
    src.start(this.nextTime);
    this.nextTime += buf.duration;

    this.sources.push(src);
    src.onended = () => {
      this.sources = this.sources.filter((s) => s !== src);
      this.notifyIdle();
    };
  }

  /** Resolves when all scheduled buffers have finished playing. */
  whenIdle(): Promise<void> {
    if (this.sources.length === 0) return Promise.resolve();
    return new Promise((resolve) => {
      this.idleWaiters.push(resolve);
    });
  }

  private notifyIdle() {
    if (this.sources.length === 0 && this.idleWaiters.length > 0) {
      const waiters = this.idleWaiters;
      this.idleWaiters = [];
      for (const w of waiters) w();
    }
  }
}

export class LiveCallSession {
  private ws: WebSocket | null = null;
  private stream: MediaStream | null = null;
  private audioCtx: AudioContext | null = null;
  private processor: ScriptProcessorNode | null = null;
  private player: PcmPlayer | null = null;
  private pendingPcm: number[] = [];
  private active = false;
  private agentSpeaking = false;
  private bargeFrames = 0;
  private bargeSent = false;
  private playbackRate = DEFAULT_PLAYBACK_RATE;
  private micEnabled = true;
  private callbacks: LiveCallCallbacks;

  constructor(callbacks: LiveCallCallbacks) {
    this.callbacks = callbacks;
  }

  get isActive() {
    return this.active;
  }

  get isMicEnabled() {
    return this.micEnabled;
  }

  setMicEnabled(enabled: boolean) {
    this.micEnabled = enabled;
    if (!enabled) {
      this.bargeFrames = 0;
      this.pendingPcm = [];
    }
    this.callbacks.onMicEnabled?.(enabled);
  }

  async start() {
    if (this.active) return;

    this.callbacks.onStatus("connecting");

    try {
      await assertBackendReachable();

      this.stream = await navigator.mediaDevices.getUserMedia({
        audio: {
          channelCount: 1,
          echoCancellation: true,
          noiseSuppression: true,
          autoGainControl: true,
        },
        video: false,
      });

      this.audioCtx = new AudioContext();
      await this.audioCtx.resume();
      this.player = new PcmPlayer(this.audioCtx, this.playbackRate);

      const url = wsUrl();
      const ws = new WebSocket(url);
      ws.binaryType = "arraybuffer";
      this.ws = ws;

      await new Promise<void>((resolve, reject) => {
        let settled = false;
        const finish = (fn: () => void) => {
          if (settled) return;
          settled = true;
          window.clearTimeout(timeout);
          fn();
        };

        const timeout = window.setTimeout(
          () => finish(() => reject(new Error(`Connection timed out (${url})`))),
          10_000,
        );

        ws.onerror = () =>
          finish(() => reject(new Error(`WebSocket connection failed (${url})`)));

        ws.onclose = (ev) =>
          finish(() =>
            reject(
              new Error(
                `WebSocket closed before ready (${url}, code=${ev.code})`,
              ),
            ),
          );

        ws.onmessage = (ev) => {
          if (typeof ev.data === "string") {
            this.handleText(ev.data, () => finish(resolve));
          }
        };
      });

      const onMessage = (ev: MessageEvent) => {
        if (typeof ev.data === "string") {
          this.handleText(ev.data);
        } else if (ev.data instanceof ArrayBuffer) {
          this.agentSpeaking = true;
          this.bargeSent = false;
          this.player?.enqueue(new Uint8Array(ev.data));
          this.callbacks.onStatus("speaking");
        }
      };

      ws.onmessage = onMessage;
      ws.onclose = () => {
        if (this.active) {
          this.callbacks.onError("Connection lost");
          this.stop("error");
        }
      };

      this.startMicCapture();
      this.active = true;
      this.callbacks.onStatus("listening");
    } catch (e) {
      this.releaseResources();
      throw e;
    }
  }

  stop(status: LiveCallStatus = "idle") {
    this.releaseResources();
    this.callbacks.onStatus(status);
  }

  private releaseResources() {
    this.active = false;
    this.agentSpeaking = false;
    this.bargeSent = false;
    this.bargeFrames = 0;
    this.pendingPcm = [];
    this.micEnabled = true;

    this.processor?.disconnect();
    this.processor = null;

    this.player?.stop();
    this.stream?.getTracks().forEach((t) => t.stop());
    this.stream = null;

    if (this.ws?.readyState === WebSocket.OPEN) {
      this.ws.close();
    }
    this.ws = null;

    void this.audioCtx?.close();
    this.audioCtx = null;
    this.player = null;
  }

  private startMicCapture() {
    if (!this.audioCtx || !this.stream || !this.ws) return;

    const source = this.audioCtx.createMediaStreamSource(this.stream);
    const processor = this.audioCtx.createScriptProcessor(4096, 1, 1);
    this.processor = processor;

    processor.onaudioprocess = (e) => {
      if (!this.active || !this.ws || this.ws.readyState !== WebSocket.OPEN) return;
      if (!this.micEnabled) return;

      const input = e.inputBuffer.getChannelData(0);
      const resampled = resampleLinear(input, this.audioCtx!.sampleRate, MIC_RATE);
      const pcm = floatTo16Bit(resampled);

      if (this.agentSpeaking && !this.bargeSent) {
        let sum = 0;
        for (let i = 0; i < resampled.length; i++) sum += resampled[i] * resampled[i];
        const rms = Math.sqrt(sum / resampled.length);
        if (rms >= BARGE_RMS) {
          this.bargeFrames += 1;
          if (this.bargeFrames >= BARGE_FRAMES) {
            this.fireBargeIn();
          }
        } else {
          this.bargeFrames = 0;
        }
      }

      for (let i = 0; i < pcm.length; i++) {
        this.pendingPcm.push(pcm[i]);
      }
      while (this.pendingPcm.length >= FRAME_SAMPLES) {
        const frame = this.pendingPcm.splice(0, FRAME_SAMPLES);
        const bytes = new Uint8Array(frame.length * 2);
        const view = new DataView(bytes.buffer);
        for (let i = 0; i < frame.length; i++) {
          view.setInt16(i * 2, frame[i], true);
        }
        this.ws.send(bytes);
      }
    };

    const silent = this.audioCtx.createGain();
    silent.gain.value = 0;
    source.connect(processor);
    processor.connect(silent);
    silent.connect(this.audioCtx.destination);
  }

  private fireBargeIn() {
    if (this.bargeSent || !this.ws || this.ws.readyState !== WebSocket.OPEN) return;
    this.bargeSent = true;
    this.bargeFrames = 0;
    this.agentSpeaking = false;
    this.player?.stop();
    this.ws.send(JSON.stringify({ type: "barge_in" }));
    this.callbacks.onStatus("listening");
  }

  private handleText(raw: string, onReady?: () => void) {
    let msg: Record<string, unknown>;
    try {
      msg = JSON.parse(raw);
    } catch {
      return;
    }

    switch (msg.type) {
      case "ready":
        if (typeof msg.call_id === "string") {
          this.callbacks.onCallId?.(msg.call_id);
        }
        if (typeof msg.tts_sample_rate === "number" && msg.tts_sample_rate >= 24_000) {
          this.playbackRate = msg.tts_sample_rate;
          this.player?.setSampleRate(msg.tts_sample_rate);
        }
        onReady?.();
        break;
      case "transcribing":
        this.agentSpeaking = false;
        this.bargeSent = false;
        this.bargeFrames = 0;
        this.callbacks.onStatus("transcribing");
        break;
      case "processing":
        this.agentSpeaking = false;
        this.bargeSent = false;
        this.bargeFrames = 0;
        this.callbacks.onStatus("processing");
        break;
      case "barged_in":
        this.agentSpeaking = false;
        this.bargeSent = true;
        this.player?.stop();
        this.callbacks.onStatus("listening");
        break;
      case "turn_complete": {
        this.agentSpeaking = false;
        this.bargeSent = false;
        this.bargeFrames = 0;
        const lat = msg.latency as Record<string, unknown> | undefined;
        const turn: TurnMessage = {
          type: "turn_complete",
          transcript: String(msg.transcript ?? ""),
          response: String(msg.response ?? ""),
          barged_in: Boolean(msg.barged_in),
          first_audible_ms:
            typeof msg.first_audible_ms === "number" ? msg.first_audible_ms : null,
          total_turn_ms: typeof msg.total_turn_ms === "number" ? msg.total_turn_ms : null,
          latency: lat
            ? {
                asr_complete_ms: typeof lat.asr_complete_ms === "number" ? lat.asr_complete_ms : null,
                llm_first_token_ms:
                  typeof lat.llm_first_token_ms === "number" ? lat.llm_first_token_ms : null,
                tts_first_chunk_ms:
                  typeof lat.tts_first_chunk_ms === "number" ? lat.tts_first_chunk_ms : null,
                playback_start_ms:
                  typeof lat.playback_start_ms === "number" ? lat.playback_start_ms : null,
                total_turn_ms: typeof lat.total_turn_ms === "number" ? lat.total_turn_ms : null,
              }
            : undefined,
        };
        this.callbacks.onTurn(turn);
        if (turn.barged_in) {
          this.callbacks.onStatus("listening");
        } else {
          void this.player?.whenIdle().then(() => {
            if (this.active) this.callbacks.onStatus("listening");
          });
        }
        break;
      }
      case "error":
        this.callbacks.onError(String(msg.error ?? "Unknown error"));
        this.stop("error");
        break;
    }
  }
}
