# Integration fixture matrix

Static fixtures used by `tests/cli/` and layer integration tests; runtime-only fixtures
(Git repos, secrets, baseline regressions, missing toolchains) are created in `TempDir`
so the repository itself never contains credential-shaped strings.

| Fixture | Covers |
|---|---|
| `python_simple` | Single-language Python |
| `javascript_simple` | Single-language JavaScript |
| `typescript_simple` | Single-language TypeScript |
| `rust_simple` | Single-language Rust |
| `mixed_js_ts` | Mixed JS/TS |
| `mixed_python_rust` | Mixed Python/Rust |
| `monorepo_cargo_npm` | Cargo + npm workspaces |
| `generated_vendor` | Generated, vendored, ignored build output |
| `malformed_config` | Unsupported config schema version |
