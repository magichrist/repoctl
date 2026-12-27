# Testing, CI, Reliability

## Repoctl tests
Unit-test config parsing/versioning, path normalization, detection evidence, classifications, task ordering/concurrency, command construction, exit mapping, diagnostic normalization, baseline fingerprints, ratchets, Git diff parsing, and commit message rules.

Integration fixtures:
- Python, JavaScript, TypeScript, Rust single-language repos;
- mixed JS/TS and Python/Rust;
- monorepos/workspaces;
- generated/vendor/build directories;
- missing toolchains;
- malformed/old configs;
- secrets and prohibited files;
- baseline regressions.

End-to-end tests run Repoctl as a subprocess and assert exit status, output schema, no unintended file mutations, and child process cleanup.

## CI for Repoctl
- `cargo fmt --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test --all-targets`
- docs tests
- dependency audit
- secret scan
- Linux/macOS/Windows build and test
- CLI smoke tests and fixture integration tests

## Safety/performance
Skip ignored/generated/vendor directories by default; bound concurrency; use timeouts; avoid shell interpolation; handle spaces and Unicode paths; test symlinks and root boundaries; do not mutate files during detect/inspect/doctor/check/verify. `init` preserves existing files and reports conflicts before writing.

## Managed-repo CI
Provide an optional GitHub Actions template for `repoctl doctor` and `repoctl verify`. Path filters may optimize PR jobs, but main and release workflows must retain full verification.
