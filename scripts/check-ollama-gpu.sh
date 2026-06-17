#!/usr/bin/env bash
# Check whether Ollama is using CUDA GPU (not CPU or Vulkan fallback).
set -euo pipefail

ok=0

if ! command -v ollama >/dev/null; then
  echo "ollama: not installed"
  exit 1
fi

if ! curl -sf http://127.0.0.1:11434/api/version >/dev/null 2>&1; then
  echo "ollama: not running on :11434"
  exit 1
fi

if command -v nvidia-smi >/dev/null 2>&1; then
  echo "nvidia-smi:"
  nvidia-smi --query-gpu=name,driver_version,memory.used,memory.total,utilization.gpu --format=csv,noheader 2>/dev/null || true
  echo ""
fi

ps_out="$(ollama ps 2>/dev/null || true)"
if [[ -n "$ps_out" ]]; then
  echo "ollama ps:"
  echo "$ps_out"
  echo ""
  if echo "$ps_out" | grep -q '100% CPU'; then
    echo "STATUS: models are on CPU (slow)"
    ok=1
  elif echo "$ps_out" | grep -qiE 'GPU|100% GPU'; then
    echo "STATUS: models on GPU"
  fi
fi

if curl -sf http://127.0.0.1:11434/api/ps >/dev/null 2>&1; then
  vram="$(curl -sf http://127.0.0.1:11434/api/ps | python3 -c "
import json,sys
d=json.load(sys.stdin)
models=d.get('models') or []
if not models:
    print('0')
else:
    print(models[0].get('size_vram', 0))
" 2>/dev/null || echo 0)"
  if [[ "${vram:-0}" == "0" ]] && [[ -n "$ps_out" ]] && echo "$ps_out" | grep -qv 'NAME'; then
    echo "STATUS: loaded model reports size_vram=0 (likely CPU)"
    ok=1
  fi
fi

if command -v journalctl >/dev/null 2>&1; then
  compute="$(journalctl -u ollama -n 200 --no-pager 2>/dev/null | grep 'inference compute' | tail -1 || true)"
  if [[ -n "$compute" ]]; then
    echo ""
    echo "last discovery:"
    echo "$compute"
    if echo "$compute" | grep -q 'library=cpu'; then
      echo "STATUS: Ollama only sees CPU backend"
      ok=1
    elif echo "$compute" | grep -qiE 'library=CUDA|library=cuda'; then
      echo "STATUS: CUDA backend available"
    elif echo "$compute" | grep -qi 'library=Vulkan'; then
      echo "STATUS: Vulkan backend (upgrade driver 580+ for native CUDA)"
      ok=1
    fi
  fi
fi

if [[ "$ok" -ne 0 ]]; then
  echo ""
  echo "Fix (requires sudo, one-time):"
  echo "  sudo bash scripts/configure-ollama-gpu.sh"
  exit 1
fi

exit 0
