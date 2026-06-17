#!/usr/bin/env bash
# Apply database migrations with sqlx-cli.
# Install once: cargo install sqlx-cli --no-default-features --features rustls,postgres
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# Load DATABASE_URL from .env if present.
if [ -f .env ]; then
  set -a; . ./.env; set +a
fi

: "${DATABASE_URL:?DATABASE_URL must be set (see .env.example)}"

sqlx migrate run --source infra/migrations
