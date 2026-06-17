# Luma Voicebot Service

Greenfield AI phone-agent platform focused on **extremely low latency** and **natural conversations**.

Development starts with **simulated calls** on local hardware. The `main` branch targets Apple
Silicon (MLX); the `linux` branch targets NVIDIA CUDA. Telephony (Asterisk + Peoplefone) is
introduced only after the voice pipeline is proven.

## Core philosophy

- Prove the voice loop first.
- Optimize latency before features.
- Keep infrastructure simple.
- Use local speech models, API LLMs.
- Measure everything.

## Architecture (development / simulated)

```
Microphone / WAV → Silero VAD → Parakeet ASR → GPT-5 → Chatterbox-Turbo → Playback
```

## Latency targets

| Stage                 | Target   |
| --------------------- | -------- |
| VAD end of speech     | < 200 ms |
| ASR completion        | < 300 ms |
| LLM first token       | < 500 ms |
| TTS first chunk       | < 200 ms |
| First audible response| < 1000 ms|
| Long-term goal        | < 600 ms |

## Repository layout

```
Luma/
├── docker-compose.yml      # Postgres, Redis, Chatterbox (Asterisk later)
├── .env.example
├── backend/                # Rust workspace
│   └── crates/
│       ├── luma-api        # REST + WebSocket + health checks
│       ├── luma-core       # Call state machine + orchestration + latency
│       ├── luma-voice      # Silero VAD + Parakeet ASR abstractions
│       ├── luma-tts        # Chatterbox client
│       ├── luma-llm        # LLM abstraction (OpenAI/Anthropic/Gemini)
│       ├── luma-tools      # Tool abstraction (calendar/CRM/...)
│       ├── luma-store      # PostgreSQL + Redis persistence
│       └── luma-telephony  # Simulated audio + Asterisk ARI (later)
├── frontend/               # SolidJS + TypeScript + Vite admin app
├── infra/
│   ├── asterisk/           # Asterisk config (Phase 2)
│   └── migrations/         # SQL migrations
├── models/                 # Local speech model artifacts (gitignored)
└── scripts/                # Dev helper scripts
```

## Quickstart (Phase 0 — fully local on Linux)

Prerequisites: Rust, Docker, Node 20+, Python 3.12, [Ollama](https://ollama.com/download/linux),
NVIDIA drivers + CUDA (Quadro/RTX class GPU recommended; CPU fallback works but is slower).

```bash
git checkout linux
cp .env.example .env

# Optional: place a >5 s reference WAV for Chatterbox voice cloning
mkdir -p models/voices
# cp your-voice.wav models/voices/default.wav

# One command: Ollama + Whisper ASR + TTS sidecars + Postgres + API
scripts/local-stack.sh

# Admin UI (separate terminal)
cd frontend && npm install && npm run dev
# → https://localhost:4040 — run `bash scripts/dev-certs.sh` once if the browser warns
```

Local stack (no cloud APIs):

| Stage | Dev (linux branch) | Production (Phase 3) |
|-------|--------------------|----------------------|
| ASR | faster-whisper `large-v3-turbo` (CUDA) | Parakeet TDT |
| LLM | Ollama `llama3.2:3b` / `qwen2.5:7b` / `deepseek-r1:8b` / `deepseek-r1:32b` | GPT-5 / API |
| TTS | Chatterbox-Turbo (CUDA) | Chatterbox-Turbo |

Helper scripts live in [`scripts/`](./scripts):

- `scripts/dev.sh` — start infra and the backend.
- `scripts/migrate.sh` — apply database migrations via `sqlx-cli`.
- `scripts/sim-call.sh <file.wav>` — CLI helper to exercise the pipeline with a WAV file.

## Build order

1. Workspace scaffold ✅
2. Simulated call (live microphone via admin UI)
3. Silero VAD
4. Parakeet ASR
5. GPT-5 streaming
6. Chatterbox-Turbo
7. Barge-in
8. Latency metrics
9. Admin UI
10. ASR benchmarking
11. Asterisk integration
12. Peoplefone integration

## Status

Phase 0 scaffold is in place: the Rust workspace compiles, the API serves `/health` and `/ready`,
the database schema and persistence layer exist, and every crate exposes the traits/abstractions
described in the design. Voice/ASR/TTS/LLM providers are wired as abstractions with working
HTTP/streaming skeletons and clearly marked `TODO` integration points for later phases.
