#!/usr/bin/env bash
# Always-on OpenAI-compatible API for local Ollama (remote clients + API key).
#
#   sudo bash scripts/configure-ollama-api.sh
#   bash scripts/stop-voice-stack.sh
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "Run with sudo: sudo bash scripts/configure-ollama-api.sh" >&2
  exit 1
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROXY_DIR="$ROOT/infra/ollama"
VENV="$PROXY_DIR/.venv"
API_ENV="/etc/ollama/api.env"
SERVICE_SRC="$PROXY_DIR/ollama-api.service"
SERVICE_DST="/etc/systemd/system/ollama-api.service"

if ! command -v python3.12 >/dev/null; then
  echo "python3.12 required" >&2
  exit 1
fi

install -d -m 755 /etc/ollama

if [[ ! -f "$API_ENV" ]]; then
  KEY="$(openssl rand -hex 32)"
  echo "OLLAMA_API_KEY=$KEY" > "$API_ENV"
  chmod 640 "$API_ENV"
  chown root:leopard "$API_ENV"
  echo "==> created $API_ENV"
  echo "==> API key (save this — shown once): $KEY"
else
  echo "==> using existing $API_ENV"
  KEY="$(grep -E '^OLLAMA_API_KEY=' "$API_ENV" | head -1 | cut -d= -f2-)"
  echo "==> API key: $KEY"
fi

echo "==> Python venv for API gateway"
if [[ ! -x "$VENV/bin/python" ]]; then
  python3.12 -m venv "$VENV"
fi
"$VENV/bin/pip" install -q -U pip
"$VENV/bin/pip" install -q -r "$PROXY_DIR/requirements-proxy.txt"

# Ollama: GPU + single model + localhost only (proxy is the public entrypoint)
if [[ -f "$PROXY_DIR/gpu.conf" ]]; then
  install -d -m 755 /etc/systemd/system/ollama.service.d
  cp "$PROXY_DIR/gpu.conf" /etc/systemd/system/ollama.service.d/gpu.conf
fi

# Stop resource-heavy sidecars before (re)starting API stack
if [[ -x "$ROOT/scripts/stop-voice-stack.sh" ]]; then
  bash "$ROOT/scripts/stop-voice-stack.sh" || true
fi

sed "s|/home/leopard/luma|$ROOT|g" "$SERVICE_SRC" > "$SERVICE_DST"
systemctl daemon-reload
systemctl enable ollama ollama-api
systemctl restart ollama
sleep 2
systemctl restart ollama-api

echo "==> waiting for ollama"
for _ in $(seq 1 60); do
  curl -sf http://127.0.0.1:11434/api/version >/dev/null 2>&1 && break
  sleep 1
done

echo "==> waiting for API gateway"
for _ in $(seq 1 30); do
  curl -sf http://127.0.0.1:11435/health >/dev/null 2>&1 && break
  sleep 1
done

HOST_IP="$(hostname -I | awk '{print $1}')"
echo ""
echo "OpenAI-compatible endpoint:"
echo "  base_url: http://${HOST_IP}:11435/v1/"
echo "  api_key:  $KEY"
echo ""
echo "Example:"
echo "  curl -s http://${HOST_IP}:11435/v1/models -H \"Authorization: Bearer $KEY\""
echo ""
systemctl --no-pager --full status ollama-api | head -12
