#!/usr/bin/env bash
# Pull default Ollama chat models (idempotent).
set -euo pipefail

if ! command -v ollama >/dev/null; then
  echo "ollama not found — install from https://ollama.com/download/linux" >&2
  exit 1
fi

OLLAMA_MODELS=(
  "llama3.2:3b"      # fast default (~2 GB)
  "qwen2.5:7b"       # general chat (~4.7 GB)
  "deepseek-r1:8b"   # reasoning model (~5.2 GB)
  "deepseek-r1:32b"  # strongest local reasoning (~20 GB, needs ~24 GB VRAM)
)

for m in "${OLLAMA_MODELS[@]}"; do
  if ollama list 2>/dev/null | awk 'NR>1 {print $1}' | grep -qx "$m"; then
    echo "==> ollama: $m already present"
  else
    echo "==> pulling $m (first run may download several GB)"
    ollama pull "$m"
  fi
done

echo "==> ollama chat models ready"
