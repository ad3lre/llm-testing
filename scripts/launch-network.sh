#!/usr/bin/env bash
# Launch Luma for LAN access (HTTPS web UI + mic from other devices).
#
# From your Mac/phone on the same network:
#   https://<this-machine-ip>:5173
# Accept the self-signed certificate warning once, then allow microphone access.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$HOME/.local/share/fnm:$PATH"
eval "$(fnm env 2>/dev/null)" 2>/dev/null || true
# shellcheck disable=SC1091
[ -f "$HOME/.cargo/env" ] && source "$HOME/.cargo/env"

PID_DIR="$ROOT/.local-stack"
mkdir -p "$PID_DIR"

LAN_IP="$(hostname -I | awk '{print $1}')"

stop_pidfile() {
  local name="$1"
  local f="$PID_DIR/$name.pid"
  [ -f "$f" ] || return 0
  kill "$(cat "$f")" 2>/dev/null || true
  rm -f "$f"
}

if [ "${1:-}" = "stop" ]; then
  stop_pidfile api
  stop_pidfile frontend
  scripts/local-stack.sh stop 2>/dev/null || true
  echo "stopped network stack"
  exit 0
fi

[ -f .env ] || cp .env.example .env

echo "==> ensuring infra"
docker compose up -d postgres redis >/dev/null
until docker compose exec -T postgres pg_isready -U luma -d luma >/dev/null 2>&1; do sleep 1; done

if ! curl -sf http://127.0.0.1:11434/api/tags >/dev/null 2>&1; then
  echo "ERROR: Ollama is not running (needed for LLM)" >&2
  exit 1
fi

start_sidecar() {
  local name="$1" port="$2" module="$3"
  if curl -sf "http://127.0.0.1:$port/health" >/dev/null 2>&1; then
    echo "==> $name already healthy on :$port"
    return 0
  fi
  stop_pidfile "$name"
  echo "==> starting $name on :$port"
  set -a && . "$ROOT/.env" && set +a
  "$ROOT/sidecars/.venv/bin/uvicorn" "$module" \
    --app-dir "$ROOT/sidecars" --host 0.0.0.0 --port "$port" \
    >"$PID_DIR/$name.log" 2>&1 &
  echo $! >"$PID_DIR/$name.pid"
  for _ in $(seq 1 120); do
    curl -sf "http://127.0.0.1:$port/health" >/dev/null 2>&1 && return 0
    sleep 2
  done
  echo "ERROR: $name failed to start — see $PID_DIR/$name.log" >&2
  exit 1
}

start_sidecar asr 8002 asr_server:app
start_sidecar tts 8001 tts_server:app

stop_pidfile api
echo "==> starting luma-api on 0.0.0.0:8080"
cd "$ROOT/backend"
cargo run -p luma-api >"$PID_DIR/api.log" 2>&1 &
echo $! >"$PID_DIR/api.pid"
cd "$ROOT"
for _ in $(seq 1 60); do
  curl -sf http://127.0.0.1:8080/health >/dev/null 2>&1 && break
  sleep 1
done

stop_pidfile frontend
echo "==> starting frontend on https://0.0.0.0:5173"
cd "$ROOT/frontend"
npm run dev -- --host 0.0.0.0 >"$PID_DIR/frontend.log" 2>&1 &
echo $! >"$PID_DIR/frontend.pid"
cd "$ROOT"
for _ in $(seq 1 30); do
  curl -skf https://127.0.0.1:5173/ >/dev/null 2>&1 && break
  sleep 1
done

echo ""
echo "Luma is live on your network:"
echo "  Web UI:  https://${LAN_IP}:5173"
echo "  API:     http://${LAN_IP}:8080  (proxied through the UI)"
echo ""
echo "On your Mac:"
echo "  1. Open https://${LAN_IP}:5173"
echo "  2. Accept the certificate warning (self-signed dev cert)"
echo "  3. Click Start call and allow microphone access"
echo ""
echo "Logs: $PID_DIR/*.log"
echo "Stop: scripts/launch-network.sh stop"
