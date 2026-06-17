#!/usr/bin/env bash
# Warm up faster-whisper ASR + Chatterbox model caches.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

WHISPER_MODEL="${WHISPER_MODEL:-turbo}"
CHATTERBOX_ENGINE="${CHATTERBOX_ENGINE:-multilingual}"
CHATTERBOX_LANGUAGE="${CHATTERBOX_LANGUAGE:-de}"
CHATTERBOX_REFERENCE_WAV="${CHATTERBOX_REFERENCE_WAV:-}"

if [ -x "$ROOT/sidecars/.venv/bin/python" ]; then
  echo "==> warming up faster-whisper model cache"
  WHISPER_MODEL="$WHISPER_MODEL" \
    "$ROOT/sidecars/.venv/bin/python" - <<'PY' || echo "    (whisper warmup skipped)"
import os
import numpy as np
from faster_whisper import WhisperModel

model_id = os.environ["WHISPER_MODEL"]
device = "cuda"
compute_type = "float16"
try:
    import torch
    if not torch.cuda.is_available():
        device = "cpu"
        compute_type = "int8"
except ImportError:
    device = "cpu"
    compute_type = "int8"

print(f"loading {model_id} on {device}...")
model = WhisperModel(model_id, device=device, compute_type=compute_type)
list(model.transcribe(
    np.zeros(16000, dtype=np.float32),
    language="de",
    temperature=0.0,
    condition_on_previous_text=False,
    vad_filter=False,
)[0])
print("faster-whisper ready")
PY

  echo "==> warming up Chatterbox ($CHATTERBOX_ENGINE, first run may download several GB)"
  CHATTERBOX_ENGINE="$CHATTERBOX_ENGINE" CHATTERBOX_LANGUAGE="$CHATTERBOX_LANGUAGE" \
  CHATTERBOX_REFERENCE_WAV="$CHATTERBOX_REFERENCE_WAV" \
    "$ROOT/sidecars/.venv/bin/python" - <<'PY' || echo "    (chatterbox warmup skipped)"
import os
import torch

engine = os.environ.get("CHATTERBOX_ENGINE", "multilingual")
lang = os.environ.get("CHATTERBOX_LANGUAGE", "de")
device = "cuda" if torch.cuda.is_available() else "cpu"
print(f"loading Chatterbox ({engine}) on {device}...")

if engine == "turbo":
    from chatterbox.tts_turbo import ChatterboxTurboTTS
    model = ChatterboxTurboTTS.from_pretrained(device=device)
    wav = model.generate("Bereit.")
else:
    from chatterbox.mtl_tts import ChatterboxMultilingualTTS
    model = ChatterboxMultilingualTTS.from_pretrained(device=device)
    wav = model.generate("Bereit.", language_id=lang)

print(f"chatterbox ready ({wav.shape[-1]} samples @ {model.sr} Hz)")
PY
fi

echo "==> local models ready"
