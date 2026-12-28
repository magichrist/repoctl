# repoctl

A local-first Rust CLI for repository engineering across **Python, JavaScript, TypeScript, and Rust**.
Repoctl detects project structure and orchestrates existing tools, policies, quality ratchets, agent
workflows, Git gates, and release checks. It does not reimplement compilers, formatters, linters, or
test frameworks, and it never commits, pushes, or publishes automatically.

## Install

```sh
cargo build --release
# binary: target/release/repoctl
```

## Quick start

```sh
repoctl init          # create .repoctl/ and starter AGENTS.md (preserves existing files)
repoctl doctor        # check required tools and installation hints
repoctl detect        # report detected languages, manifests, workspaces, evidence
repoctl inspect       # summarize project structure and active policy
repoctl check         # non-mutating format check, lint, type check, config validation
repoctl test --changed
repoctl build
repoctl verify        # authoritative full gate
repoctl commit-gate -m "feat: add example"
repoctl kaizen        # quality/hygiene ratchet (--refresh is explicit)
repoctl agent         # compact context packet (--validate, --report)
repoctl release       # release readiness checks, never publishes
```

Global flags: `--format human|json|sarif`, `--quiet`, `--verbose`, `--no-color`, `--root <path>`.

Exit codes: `0` success, `1` policy/check failure, `2` usage/config error, `3` required tool missing,
`4` tool execution failure, `5` internal error, `130` interrupted.

## Configuration

Project configuration lives under `.repoctl/`:

- `config.yaml` — project, detection, paths, tools, agent, workflow preferences (v1)
- `policies.yaml` — architecture, invariants, complexity, Git, documentation, security, Kaizen (v1)
- `baseline.json` — normalized existing violations with stable rule IDs and fingerprints (v1)
- `workflows/default.yaml` — optional custom task sequences (v1)

See `repoctl_plan/examples/` for a complete example and `repoctl_plan/plans/` for the full design.

## Local pre-push gates

Run `scripts/local-ci.sh` before pushing; it mirrors the GitHub Actions quality gates
(`cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`,
`cargo test --all-targets`, `cargo test --doc`, build, and CLI smoke tests). To enforce
it automatically on every push:

```sh
git config core.hooksPath .githooks
```

`Cargo.toml` also denies `unsafe` code and clippy `all`/`correctness`/`suspicious` so
`cargo clippy` catches these locally even without extra flags.

## CI template

`templates/ci/repoctl.yml` can be copied into a managed repository's `.github/workflows/` to run
`repoctl doctor` and `repoctl verify`. PR jobs may use path filters; `main` and release jobs must
retain full verification.

## License

MIT OR Apache-2.0
