#!/usr/bin/env bash
# Generate browser-trusted dev HTTPS certs for the Vite frontend (via mkcert).
#
# Run once (or after your LAN IP changes):
#   bash scripts/dev-certs.sh
#
# mkcert -install prompts for sudo once to trust the local CA system-wide.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CERT_DIR="$ROOT/frontend/.certs"
mkdir -p "$CERT_DIR"

export PATH="$HOME/.local/bin:$PATH"

install_mkcert() {
  if command -v mkcert >/dev/null; then
    return 0
  fi
  echo "==> installing mkcert to ~/.local/bin"
  mkdir -p "$HOME/.local/bin"
  arch="$(uname -m)"
  case "$arch" in
    x86_64) mkcert_arch="amd64" ;;
    aarch64|arm64) mkcert_arch="arm64" ;;
    *)
      echo "unsupported arch for mkcert download: $arch" >&2
      echo "install mkcert manually: https://github.com/FiloSottile/mkcert" >&2
      exit 1
      ;;
  esac
  ver="v1.4.4"
  url="https://github.com/FiloSottile/mkcert/releases/download/${ver}/mkcert-${ver}-linux-${mkcert_arch}"
  curl -fsSL "$url" -o "$HOME/.local/bin/mkcert"
  chmod +x "$HOME/.local/bin/mkcert"
}

install_mkcert

echo "==> trusting local CA (sudo may prompt once)"
if ! mkcert -install; then
  echo "WARN: could not install the local CA — certs will still work after you run: mkcert -install" >&2
fi

LAN_IP="$(hostname -I | awk '{print $1}')"
names=(localhost 127.0.0.1 ::1)
if [ -n "$LAN_IP" ]; then
  names+=("$LAN_IP")
fi

echo "==> generating certs for: ${names[*]}"
mkcert -cert-file "$CERT_DIR/cert.pem" -key-file "$CERT_DIR/key.pem" "${names[@]}"

echo ""
echo "Dev certs ready: $CERT_DIR"
echo "Restart the frontend: cd frontend && npm run dev"
echo ""
echo "If the browser still warns, trust the local CA on this machine:"
echo "  mkcert -install"
echo ""
echo "Other devices on your LAN (Mac/phone) must also trust the CA:"
echo "  $(mkcert -CAROOT)/rootCA.pem"
