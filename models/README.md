# Models

Local speech model artifacts live here (gitignored). Populate during the voice phases:

- `silero_vad.onnx` — Silero VAD model.
- `parakeet-tdt/` — NVIDIA Parakeet TDT (primary ASR). On macOS during early
  development, Parakeet is served via an HTTP sidecar (`PARAKEET_URL`).
- `voices/` — reference WAVs for Chatterbox-Turbo voice cloning (must be >5 s; use `default.wav`).

Nothing in this directory is committed except this README and `.gitkeep`.
