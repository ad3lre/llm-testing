#!/usr/bin/env bash
# Start the full local Luma dev stack (Linux + NVIDIA CUDA).
#
#   LLM  → Ollama (llama3.2:3b) on :11434
#   ASR  → faster-whisper sidecar on :8002 (CUDA / CPU)
#   TTS  → Chatterbox-Turbo sidecar on :8001 (24 kHz)
#   DB   → Postgres + Redis via docker compose
#   API  → luma-api on :8080
#
# Usage:
#   scripts/local-stack.sh          # start everything
#   scripts/local-stack.sh stop     # stop sidecars + ollama (keeps docker)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

PID_DIR="$ROOT/.local-stack"
mkdir -p "$PID_DIR"

stop_all() {
  for f in "$PID_DIR"/*.pid; do
    [ -f "$f" ] || continue
    pid=$(cat "$f")
    kill "$pid" 2>/dev/null || true
    rm -f "$f"
  done
  echo "stopped local sidecars"
}

if [ "${1:-}" = "stop" ]; then
  stop_all
  exit 0
fi

if [ ! -f .env ]; then
  cp .env.example .env
  echo "created .env from .env.example — review before production use"
fi

# --- Python venv for sidecars ---
if [ ! -d sidecars/.venv ]; then
  echo "==> creating Python venv for sidecars (needs Python 3.12)"
  PY312="$(command -v python3.12 || command -v python3 || true)"
  if [ -z "$PY312" ]; then
    echo "python3.12 not found — install with: sudo apt install python3.12 python3.12-venv" >&2
    exit 1
  fi
  "$PY312" -m venv sidecars/.venv
  sidecars/.venv/bin/pip install -q -r sidecars/requirements.txt
fi
bash "$ROOT/scripts/setup-local-models.sh"
PY="$ROOT/sidecars/.venv/bin/python"
UVICORN="$ROOT/sidecars/.venv/bin/uvicorn"

# --- Ollama ---
if ! command -v ollama >/dev/null; then
  echo "ollama not found — install from https://ollama.com/download/linux" >&2
  exit 1
fi
if ! curl -sf http://localhost:11434/api/tags >/dev/null 2>&1; then
  echo "==> starting Ollama"
  if command -v systemctl >/dev/null && systemctl is-enabled ollama >/dev/null 2>&1; then
    sudo systemctl start ollama 2>/dev/null || true
  else
    ollama serve >"$PID_DIR/ollama.log" 2>&1 &
    echo $! >"$PID_DIR/ollama.pid"
  fi
  for _ in $(seq 1 30); do
    curl -sf http://localhost:11434/api/tags >/dev/null 2>&1 && break
    sleep 2
  done
fi
if ! curl -sf http://localhost:11434/api/tags >/dev/null 2>&1; then
  echo "Ollama is not running. Start it with: ollama serve" >&2
  exit 1
fi
if ollama ps 2>/dev/null | grep -q '100% CPU' || journalctl -u ollama -n 50 --no-pager 2>/dev/null | grep -q 'library=cpu'; then
  echo "WARN: Ollama is using CPU, not GPU — models will be very slow." >&2
  echo "      Fix: sudo bash scripts/configure-ollama-gpu.sh" >&2
fi
if ! ollama list 2>/dev/null | grep -q 'llama3.2:3b'; then
  echo "==> pulling llama3.2:3b (first run downloads ~2 GB)"
  ollama pull llama3.2:3b
fi

# --- Docker infra ---
echo "==> starting postgres + redis"
docker compose up -d postgres redis
until docker compose exec -T postgres pg_isready -U luma -d luma >/dev/null 2>&1; do sleep 1; done

stop_all

# --- ASR sidecar (:8002) ---
echo "==> starting ASR sidecar on :8002"
set -a && [ -f "$ROOT/.env" ] && . "$ROOT/.env" && set +a
WHISPER_MODEL="${WHISPER_MODEL:-turbo}" \
WHISPER_LANGUAGE="${WHISPER_LANGUAGE:-de}" \
  "$UVICORN" asr_server:app --app-dir "$ROOT/sidecars" --host 0.0.0.0 --port 8002 \
  >"$PID_DIR/asr.log" 2>&1 &
echo $! >"$PID_DIR/asr.pid"

# --- TTS sidecar (:8001) ---
echo "==> starting TTS sidecar on :8001"
set -a && [ -f "$ROOT/.env" ] && . "$ROOT/.env" && set +a
TTS_SAMPLE_RATE="${TTS_SAMPLE_RATE:-24000}" \
CHATTERBOX_TEMPERATURE="${CHATTERBOX_TEMPERATURE:-0.8}" \
CHATTERBOX_TOP_P="${CHATTERBOX_TOP_P:-0.95}" \
CHATTERBOX_TOP_K="${CHATTERBOX_TOP_K:-1000}" \
CHATTERBOX_REPETITION_PENALTY="${CHATTERBOX_REPETITION_PENALTY:-1.2}" \
CHATTERBOX_REFERENCE_WAV="${CHATTERBOX_REFERENCE_WAV:-}" \
  "$UVICORN" tts_server:app --app-dir "$ROOT/sidecars" --host 0.0.0.0 --port 8001 \
  >"$PID_DIR/tts.log" 2>&1 &
echo $! >"$PID_DIR/tts.pid"

echo "==> waiting for sidecars (model load may take several minutes on first run)"
asr_ok=0
tts_ok=0
for _ in $(seq 1 300); do
  curl -sf http://localhost:8002/health >/dev/null 2>&1 && asr_ok=1
  curl -sf http://localhost:8001/health >/dev/null 2>&1 && tts_ok=1
  if [ "$asr_ok" = 1 ] && [ "$tts_ok" = 1 ]; then break; fi
  sleep 2
done
if [ "$asr_ok" != 1 ] || [ "$tts_ok" != 1 ]; then
  echo "ERROR: sidecars not healthy after 600s (asr=$asr_ok tts=$tts_ok)" >&2
  echo "       Check logs in $PID_DIR" >&2
  exit 1
fi

echo "==> starting luma-api"
cd backend
exec cargo run -p luma-api
