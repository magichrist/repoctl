# repoctl

Local-first Rust CLI for repository engineering across Python, JS/TS, and Rust. Orchestrates
existing tools, policies, quality ratchets, and Git gates; never commits or publishes automatically.

## Build & run

```sh
cargo build
repoctl --help
```

Common commands:

```sh
repoctl init
repoctl doctor
repoctl check
repoctl test --changed
repoctl verify
repoctl commit-gate -m "feat: add example"
repoctl commit-gate --commit -m "feat: add example"   # explicit opt-in commit after all checks pass
repoctl kaizen --prune-fixed
repoctl hooks install
repoctl agent
```

Configuration lives in `.repoctl/` (`config.yaml`, `policies.yaml`, `baseline.json`, and optional
`workflows/default.yaml`); `docs/config.yaml` may also declare custom `tasks:` executed by the
safe runner. Global flags: `--format human|json|sarif`, `--quiet`, `--verbose`,
`--no-color`, `--root <path>`. CI template: `templates/ci/repoctl.yml`.

Pushing a `v*` tag triggers `.github/workflows/release.yml`: it verifies, builds ARM64 Linux/macOS
archives, and publishes a GitHub Release with the changelog, commit log, and changed files.

License: MIT OR Apache-2.0
