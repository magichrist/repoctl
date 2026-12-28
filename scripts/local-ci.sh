#!/usr/bin/env bash
# Local mirror of the GitHub Actions quality gates. Run before pushing so
# formatting, clippy, test, and CLI regressions are caught locally first.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

step() {
  printf '==> %s\n' "$1"
}

step "cargo fmt --check"
cargo fmt --check --quiet

step "cargo clippy --all-targets --all-features -- -D warnings"
cargo clippy --quiet --all-targets --all-features -- -D warnings

step "cargo test --all-targets"
cargo test --quiet --all-targets

step "cargo test --doc"
cargo test --quiet --doc

step "cargo build"
cargo build --quiet

step "CLI smoke tests"
BIN=./target/debug/repoctl
"$BIN" --version >/dev/null
"$BIN" detect >/dev/null
"$BIN" inspect >/dev/null
"$BIN" agent >/dev/null
"$BIN" doctor >/dev/null || test "$?" -eq 3

printf 'Local CI passed; safe to push.\n'
