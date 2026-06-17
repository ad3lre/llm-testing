#!/usr/bin/env bash
# Start local infra (Postgres + Redis) and run the Luma API.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [ ! -f .env ]; then
  echo "==> creating .env from .env.example"
  cp .env.example .env
fi

echo "==> starting infra (postgres, redis)"
docker compose up -d postgres redis

echo "==> waiting for postgres"
until docker compose exec -T postgres pg_isready -U luma -d luma >/dev/null 2>&1; do
  sleep 1
done

echo "==> running luma-api"
cd backend
cargo run -p luma-api
