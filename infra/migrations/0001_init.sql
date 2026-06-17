-- Luma initial schema.
-- Tracks calls, conversation turns, settings, ASR benchmarks and per-turn latency metrics.

CREATE EXTENSION IF NOT EXISTS pgcrypto;

-- A single call/session (simulated or telephony).
CREATE TABLE IF NOT EXISTS calls (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    mode        TEXT NOT NULL,                -- sim_wav | sim_live | telephony
    status      TEXT NOT NULL,                -- active | completed | failed
    started_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    ended_at    TIMESTAMPTZ
);

-- One conversational turn (user or assistant).
CREATE TABLE IF NOT EXISTS turns (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    call_id     UUID NOT NULL REFERENCES calls(id) ON DELETE CASCADE,
    role        TEXT NOT NULL,                -- user | assistant | system
    text        TEXT NOT NULL DEFAULT '',
    audio_ref   TEXT,                         -- path / object key to audio
    latency_ms  INTEGER,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_turns_call_id ON turns (call_id, created_at);

-- Arbitrary key/value settings (editable system prompt, voice config, etc.).
CREATE TABLE IF NOT EXISTS settings (
    key         TEXT PRIMARY KEY,
    value_json  JSONB NOT NULL
);

-- ASR benchmark results (Parakeet TDT vs EOU vs Voxtral, etc.).
CREATE TABLE IF NOT EXISTS asr_benchmarks (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    provider    TEXT NOT NULL,
    wav_hash    TEXT NOT NULL,
    transcript  TEXT NOT NULL,
    wer         DOUBLE PRECISION,
    latency_ms  INTEGER,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_asr_benchmarks_wav ON asr_benchmarks (wav_hash);

-- Per-turn latency breakdown. All stage timings are milliseconds relative
-- to the start of the turn (speech end).
CREATE TABLE IF NOT EXISTS call_metrics (
    id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    call_id             UUID NOT NULL REFERENCES calls(id) ON DELETE CASCADE,
    turn_id             UUID REFERENCES turns(id) ON DELETE CASCADE,
    vad_end_ms          INTEGER,
    asr_complete_ms     INTEGER,
    llm_first_token_ms  INTEGER,
    tts_first_chunk_ms  INTEGER,
    playback_start_ms   INTEGER,
    total_turn_ms       INTEGER,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_call_metrics_call_id ON call_metrics (call_id);
