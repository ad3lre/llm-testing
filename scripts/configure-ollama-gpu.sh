#!/usr/bin/env bash
# Configure Ollama systemd service for GPU inference (CUDA on driver 580+ / sm_75).
#
# Quadro RTX 4000 (Turing sm_75) on Ubuntu 24.04:
#   driver 535 + cuda_v12  -> kernel crash (device kernel image is invalid)
#   driver 535 + cuda_v13  -> GPU not discovered (CPU fallback)
#   driver 580+ + cuda_v13 -> proper CUDA inference
#
# Run once after installing the NVIDIA driver:
#   sudo bash scripts/configure-ollama-gpu.sh
#
# Then verify:
#   bash scripts/check-ollama-gpu.sh
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "Run with sudo: sudo bash scripts/configure-ollama-gpu.sh" >&2
  exit 1
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC_CONF="$ROOT/infra/ollama/gpu.conf"

if [[ ! -f "$SRC_CONF" ]]; then
  echo "ERROR: $SRC_CONF not found" >&2
  exit 1
fi

if ! command -v nvidia-smi >/dev/null 2>&1; then
  echo "ERROR: nvidia-smi not found — install NVIDIA drivers first." >&2
  exit 1
fi

if ! ls /dev/nvidia* >/dev/null 2>&1; then
  echo "ERROR: /dev/nvidia* missing — reboot after driver install or run: sudo modprobe nvidia" >&2
  exit 1
fi

DROPIN_DIR="/etc/systemd/system/ollama.service.d"
CONF="$DROPIN_DIR/gpu.conf"

mkdir -p "$DROPIN_DIR"
cp "$SRC_CONF" "$CONF"

systemctl daemon-reload
systemctl restart ollama

echo "==> waiting for ollama"
for _ in $(seq 1 60); do
  if curl -sf http://127.0.0.1:11434/api/version >/dev/null 2>&1; then
    break
  fi
  sleep 1
done

echo "==> GPU discovery (from logs)"
journalctl -u ollama -n 50 --no-pager | grep -i "inference compute" | tail -3 || true

echo ""
echo "Done. Warm a model and check placement:"
echo "  ollama run llama3.2:3b 'hi'"
echo "  ollama ps    # expect 100% GPU"
echo "  curl -s http://127.0.0.1:11434/api/ps | jq '.models[0].size_vram'"
echo "  nvidia-smi   # expect VRAM in use"
