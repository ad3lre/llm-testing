#!/usr/bin/env bash
# Stop ASR/TTS sidecars and local dev stack processes that compete for GPU/RAM.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PID_DIR="$ROOT/.local-stack"

stop_pid_file() {
  local name="$1"
  local f="$PID_DIR/${name}.pid"
  if [[ -f "$f" ]]; then
    local pid
    pid="$(cat "$f")"
    if kill -0 "$pid" 2>/dev/null; then
      echo "stopping $name (pid $pid)"
      kill "$pid" 2>/dev/null || true
      sleep 1
      kill -9 "$pid" 2>/dev/null || true
    fi
    rm -f "$f"
  fi
}

for svc in asr tts api frontend ollama; do
  stop_pid_file "$svc"
done

# Kill stray uvicorn sidecars on known ports
for port in 8001 8002; do
  if command -v fuser >/dev/null 2>&1; then
    fuser -k "${port}/tcp" 2>/dev/null || true
  fi
done

if [[ -f "$ROOT/docker-compose.yml" ]] || [[ -f "$ROOT/compose.yml" ]]; then
  if command -v docker >/dev/null && docker compose version >/dev/null 2>&1; then
    (cd "$ROOT" && docker compose stop frontend api 2>/dev/null) || true
  fi
fi

echo "voice/dev sidecars stopped"
