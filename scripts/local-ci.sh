#!/usr/bin/env bash
# Local mirror of the GitHub Actions quality gates. Run before pushing so
# formatting, clippy, test, and CLI regressions are caught locally first.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

step() {
  printf '\n==> %s\n' "$1"
}

step "cargo fmt --check"
cargo fmt --check

step "cargo clippy --all-targets --all-features -- -D warnings"
cargo clippy --all-targets --all-features -- -D warnings

step "cargo test --all-targets"
cargo test --all-targets

step "cargo test --doc"
cargo test --doc

step "cargo build"
cargo build

step "CLI smoke tests"
BIN=./target/debug/repoctl
"$BIN" --version
"$BIN" detect >/dev/null
"$BIN" inspect >/dev/null
"$BIN" agent >/dev/null
"$BIN" doctor || test "$?" -eq 3

printf '\nLocal CI passed; safe to push.\n'
