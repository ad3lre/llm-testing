#!/usr/bin/env bash
# User-space dependencies for Luma (no sudo). Safe to re-run.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"

echo "==> uv (Python package manager)"
if ! command -v uv >/dev/null; then
  curl -LsSf https://astral.sh/uv/install.sh | sh
fi

echo "==> Rust toolchain"
if ! command -v cargo >/dev/null; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  # shellcheck disable=SC1091
  source "$HOME/.cargo/env"
fi

echo "==> Node.js 20 (fnm)"
if ! command -v fnm >/dev/null; then
  curl -fsSL https://fnm.vercel.app/install | bash -s -- --install-dir "$HOME/.local/share/fnm" --skip-shell
fi
export PATH="$HOME/.local/share/fnm:$PATH"
eval "$(fnm env)"
fnm install 20
fnm use 20

echo "==> Ollama"
if ! command -v ollama >/dev/null; then
  echo "Ollama not found — run: curl -fsSL https://ollama.com/install.sh | sudo sh" >&2
  exit 1
fi
if ! systemctl is-active --quiet ollama 2>/dev/null; then
  sudo systemctl enable --now ollama 2>/dev/null || true
fi
if bash "$ROOT/scripts/check-ollama-gpu.sh" >/dev/null 2>&1; then
  echo "Ollama GPU: ok"
else
  echo "Ollama GPU: CPU fallback — run: sudo bash scripts/configure-ollama-gpu.sh"
fi

echo "==> Python sidecar venv"
uv venv sidecars/.venv --python 3.12 --clear
# pkuseg (chatterbox dep) needs numpy present at build time.
uv pip install numpy --python sidecars/.venv/bin/python
uv pip install \
  --index-strategy unsafe-best-match \
  --extra-index-url https://download.pytorch.org/whl/cu124 \
  -r sidecars/requirements.txt \
  --python sidecars/.venv/bin/python \
  --no-build-isolation-package pkuseg

echo "==> Frontend dependencies"
cd frontend
npm install
cd "$ROOT"

echo "==> Dev HTTPS certs (browser-trusted via mkcert)"
bash "$ROOT/scripts/dev-certs.sh" || echo "  skipped — run: bash scripts/dev-certs.sh"

echo "==> Ollama chat models (optional, may download several GB)"
bash "$ROOT/scripts/setup-ollama-models.sh" || true

echo "==> Warm voice model caches (optional, may download several GB)"
bash "$ROOT/scripts/setup-local-models.sh" || true

echo ""
echo "==> User deps ready."
echo "Add to ~/.bashrc if missing:"
echo '  export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$HOME/.local/share/fnm:$PATH"'
echo '  eval "$(fnm env)"'
echo ""
echo "Start Ollama (if not using systemd):"
echo "  ollama serve &"
echo ""
echo "Then launch Luma:"
echo "  cp -n .env.example .env"
echo "  scripts/local-stack.sh"
