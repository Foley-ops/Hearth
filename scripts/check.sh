#!/usr/bin/env bash
# Runs every check. Exits non-zero on the first failure.
set -euo pipefail
cd "$(dirname "$0")/.."

step() { printf '\n==> %s\n' "$*"; }

if [ ! -d web/node_modules ]; then
  step "npm ci (web)"
  npm --prefix web ci --no-audit --no-fund
fi
if [ ! -f web/dist/index.html ]; then
  step "web build (desktop shell embeds web/dist)"
  npm --prefix web run build --silent
fi

step "cargo fmt --check"
cargo fmt --all --check
step "cargo clippy -D warnings"
cargo clippy --workspace --all-targets -- -D warnings
step "cargo test"
cargo test --workspace --quiet

step "web lint"
npm --prefix web run lint --silent
step "web typecheck"
npm --prefix web run typecheck --silent
step "web unit tests"
npm --prefix web test --silent -- --run

if [ "${CHECK_E2E:-0}" = "1" ]; then
  step "e2e (playwright)"
  npm --prefix web run build --silent
  if [ ! -d e2e/node_modules ]; then npm --prefix e2e ci --no-audit --no-fund; fi
  (cd e2e && npx playwright test)
fi

printf '\nAll checks passed.\n'
