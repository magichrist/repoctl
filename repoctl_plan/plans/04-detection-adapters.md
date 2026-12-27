# Detection and Language Adapters

## Detection evidence
Use source extensions, manifests, lockfiles, workspace files, toolchain config, and conventional source/test paths. Report evidence and confidence. Do not infer language from directory names alone.

## Languages
- Python: `.py`, `.pyi`; `pyproject.toml`, `uv.lock`, `requirements*.txt`, `Pipfile`.
- JavaScript: `.js`, `.mjs`, `.cjs`, `.jsx`; `package.json`.
- TypeScript: `.ts`, `.mts`, `.cts`, `.tsx`; `tsconfig.json` and package metadata.
- Rust: `.rs`; `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`.

A package manifest alone is not proof of every language. JS and TS can coexist. Detect languages independently.

## Classification
Classify application source, tests, examples/fixtures, configuration, generated, vendored, build output, and unknown. Exclude `.git`, `.venv`, `node_modules`, `target`, `dist`, `build`, and caches by default. Respect `.gitignore` unless explicitly overridden. Do not scan binary files as source.

## Monorepos
Model each package/workspace with root, language, manifest, package name, toolchain, source/test roots, and discoverable dependencies. Support Python projects, npm/pnpm/yarn workspaces, and Cargo workspaces.

## Adapter capabilities
Each adapter detects package roots and tools, reports versions, and exposes format-check, lint, typecheck, test, build, security audit, and changed-file mapping capabilities. Every task is required, optional, or unavailable under configuration.

## Default tool choices
| Language | Format | Lint | Type | Test/build |
|---|---|---|---|---|
| Python | Ruff format check | Ruff | Pyright | pytest / configured builder |
| JavaScript | Prettier | ESLint | N/A by default | detected runner, e.g. Vitest |
| TypeScript | Prettier | ESLint | `tsc --noEmit` | detected runner, e.g. Vitest |
| Rust | `cargo fmt --check` | Clippy | `cargo check` | `cargo test`, `cargo build` |

Security integrations: Bandit and pip-audit for Python; npm/pnpm/yarn audit for JS/TS; cargo-audit/cargo-deny for Rust; Gitleaks and Semgrep across languages.

Do not install tools automatically. `doctor` explains missing requirements and installation options.
