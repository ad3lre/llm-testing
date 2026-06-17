#!/usr/bin/env bash
# Upload a WAV file to the simulated-call endpoint and print the JSON result.
# Usage: scripts/sim-call.sh path/to/audio.wav [api_base]
set -euo pipefail

WAV="${1:?usage: sim-call.sh <file.wav> [api_base]}"
API="${2:-http://localhost:8080}"

if [ ! -f "$WAV" ]; then
  echo "file not found: $WAV" >&2
  exit 1
fi

curl -sS -X POST "$API/sim/calls" -F "file=@${WAV};type=audio/wav" | (jq . 2>/dev/null || cat)
