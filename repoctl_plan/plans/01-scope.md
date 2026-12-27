# Product Scope

## Vision
A local-first Rust CLI that gives mixed-language repositories a consistent engineering lifecycle.

## Supported languages
- Python: `.py`, `.pyi`; manifests such as `pyproject.toml`, `uv.lock`, requirements files.
- JavaScript: `.js`, `.mjs`, `.cjs`, `.jsx`; `package.json`.
- TypeScript: `.ts`, `.mts`, `.cts`, `.tsx`; `tsconfig.json` and package metadata.
- Rust: `.rs`; `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`.

Support monorepos and mixed-language repositories. Distinguish application code, tests, configuration, generated files, vendored code, and build output.

## Capabilities
1. Initialize and validate `.repoctl/`.
2. Detect languages, manifests, package managers, workspaces, and toolchains.
3. Run format, lint, type, test, build, and security tools.
4. Enforce invariants, architecture boundaries, ownership, hygiene, and complexity policies.
5. Maintain quality baselines and reject new violations.
6. Provide concise context and workflows for coding agents.
7. Validate Git changes before commit.
8. Generate CI templates and release-readiness reports.

## Non-goals for v1
- Reimplement language compilers, formatters, linters, or test frameworks.
- Become a package manager.
- Automatically commit, push, merge, or publish releases.
- Require every language toolchain in every repository.
- Require a hosted service or a specific coding agent.
- Promise perfect affected-test selection before dependency mapping is reliable.

## Principles
Use established tools; make execution deterministic and auditable; report detection evidence; never treat missing required tools as passing; preserve user files during initialization.
