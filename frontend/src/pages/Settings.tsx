import { Component, For, Show, createSignal, onMount } from "solid-js";
import { api, type VoiceConfig } from "../api";

const PRESETS: Record<string, Partial<VoiceConfig> & { label: string }> = {
  de: {
    label: "Deutsch",
    locale: "de",
    asr_language: "de",
    tts_engine: "multilingual",
    tts_language: "de",
    system_prompt:
      "Du bist Luma, ein warmer, natürlicher Telefonassistent. Antworte auf Deutsch, kurz und gesprächsnah — maximal ein bis zwei Sätze. Schreibe für gesprochene Sprache: einfache Wörter, keine Abkürzungen, keine Aufzählungen, Zahlen ausschreiben. Klinge menschlich und ruhig, nicht wie ein Roboter.",
    temperature: 0.78,
    top_p: 0.92,
    repetition_penalty: 1.75,
    cfg_weight: 0.35,
    exaggeration: 0.35,
  },
  en: {
    label: "English",
    locale: "en",
    asr_language: "en",
    tts_engine: "turbo",
    tts_language: "en",
    system_prompt:
      "You are Luma, a warm, natural phone assistant. Keep replies short and conversational — one or two sentences. Write for speech: plain words, no bullet lists, spell out numbers. Sound calm and human, not robotic.",
    temperature: 0.72,
    top_p: 0.9,
    repetition_penalty: 1.15,
    cfg_weight: 0.0,
    exaggeration: 0.0,
  },
};

const TTS_LANGUAGES = [
  { id: "de", name: "German" },
  { id: "en", name: "English" },
  { id: "fr", name: "French" },
  { id: "es", name: "Spanish" },
  { id: "it", name: "Italian" },
  { id: "nl", name: "Dutch" },
  { id: "pl", name: "Polish" },
];

function defaultConfig(): VoiceConfig {
  return { ...PRESETS.de, locale: "de", asr_language: "de", tts_engine: "multilingual", tts_language: "de", reference_wav: null } as VoiceConfig;
}

export const Settings: Component = () => {
  const [cfg, setCfg] = createSignal<VoiceConfig>(defaultConfig());
  const [status, setStatus] = createSignal("");

  onMount(async () => {
    try {
      const r = await api.getVoiceConfig();
      setCfg(r.config);
    } catch (e) {
      console.error(e);
    }
  });

  const applyPreset = (key: string) => {
    const preset = PRESETS[key];
    if (!preset) return;
    setCfg((prev) => ({ ...prev, ...preset, locale: key }));
  };

  const save = async () => {
    setStatus("Applying…");
    try {
      const r = await api.setVoiceConfig(cfg());
      setCfg(r.config);
      setStatus("Saved — active on next spoken turn");
      setTimeout(() => setStatus(""), 2500);
    } catch (e) {
      setStatus(String(e));
    }
  };

  const update = <K extends keyof VoiceConfig>(key: K, value: VoiceConfig[K]) => {
    setCfg((prev) => ({ ...prev, [key]: value }));
  };

  return (
    <>
      <h1>Settings</h1>

      <h2>Language preset</h2>
      <div class="card">
        <div class="row settings-presets">
          <For each={Object.entries(PRESETS)}>
            {([key, preset]) => (
              <button
                class={cfg().locale === key ? "" : "secondary"}
                onClick={() => applyPreset(key)}
              >
                {preset.label}
              </button>
            )}
          </For>
        </div>
        <p class="muted settings-hint">
          German uses Chatterbox <strong>Multilingual</strong> + Whisper <code>de</code>.
          English uses faster <strong>Turbo</strong> TTS.
        </p>
      </div>

      <h2>Speech recognition (ASR)</h2>
      <div class="card settings-grid">
        <label>
          <span class="label">Whisper language</span>
          <select
            value={cfg().asr_language}
            onChange={(e) => update("asr_language", e.currentTarget.value)}
          >
            <For each={TTS_LANGUAGES}>{(lang) => <option value={lang.id}>{lang.name}</option>}</For>
            <option value="auto">Auto-detect</option>
          </select>
        </label>
      </div>

      <h2>Voice synthesis (TTS)</h2>
      <div class="card settings-grid">
        <label>
          <span class="label">Engine</span>
          <select
            value={cfg().tts_engine}
            onChange={(e) => update("tts_engine", e.currentTarget.value)}
          >
            <option value="multilingual">Multilingual (23 languages)</option>
            <option value="turbo">Turbo (English, faster)</option>
          </select>
        </label>
        <label>
          <span class="label">TTS language</span>
          <select
            value={cfg().tts_language}
            onChange={(e) => update("tts_language", e.currentTarget.value)}
          >
            <For each={TTS_LANGUAGES}>{(lang) => <option value={lang.id}>{lang.name}</option>}</For>
          </select>
        </label>
        <label>
          <span class="label">Reference WAV path (optional)</span>
          <input
            type="text"
            placeholder="models/voices/german.wav"
            value={cfg().reference_wav ?? ""}
            onInput={(e) => update("reference_wav", e.currentTarget.value || null)}
          />
        </label>
      </div>

      <h2>Naturalness tuning</h2>
      <div class="card settings-grid">
        <label>
          <span class="label">Temperature ({cfg().temperature.toFixed(2)})</span>
          <input
            type="range"
            min="0.5"
            max="1.0"
            step="0.01"
            value={cfg().temperature}
            onInput={(e) => update("temperature", parseFloat(e.currentTarget.value))}
          />
          <span class="muted slider-hint">Lower = steadier, higher = more varied</span>
        </label>
        <label>
          <span class="label">Expressiveness ({cfg().exaggeration.toFixed(2)})</span>
          <input
            type="range"
            min="0"
            max="1"
            step="0.05"
            value={cfg().exaggeration}
            onInput={(e) => update("exaggeration", parseFloat(e.currentTarget.value))}
          />
          <span class="muted slider-hint">Lower sounds more human and calm</span>
        </label>
        <label>
          <span class="label">Top P ({cfg().top_p.toFixed(2)})</span>
          <input
            type="range"
            min="0.8"
            max="1.0"
            step="0.01"
            value={cfg().top_p}
            onInput={(e) => update("top_p", parseFloat(e.currentTarget.value))}
          />
        </label>
        <Show when={cfg().tts_engine === "multilingual"}>
          <label>
            <span class="label">CFG weight ({cfg().cfg_weight.toFixed(2)})</span>
            <input
              type="range"
              min="0"
              max="1"
              step="0.05"
              value={cfg().cfg_weight}
              onInput={(e) => update("cfg_weight", parseFloat(e.currentTarget.value))}
            />
          </label>
        </Show>
      </div>

      <h2>System prompt</h2>
      <div class="card">
        <textarea
          value={cfg().system_prompt}
          onInput={(e) => update("system_prompt", e.currentTarget.value)}
          placeholder="Instructions for the LLM…"
        />
        <div class="row" style={{ "margin-top": "12px" }}>
          <button onClick={save}>Save & apply</button>
          <span class="muted">{status()}</span>
        </div>
      </div>
    </>
  );
};
