# Implementation Roadmap

## Phase 0 — Contract
Freeze command semantics, config v1, diagnostics/exit codes, detection evidence, and fixture matrix.

## Phase 1 — Rust CLI foundation
Cargo package, clap, logging/errors, human/JSON output, root discovery, safe filesystem abstraction, `init`, `inspect`, `doctor`, config parsing/validation.

## Phase 2 — Detection
Four-language extension/manifest detection, file classification, monorepo/workspace model, `detect` report.

## Phase 3 — Execution and adapters
Subprocess runner, tool discovery/version checks, Python/JS/TS/Rust adapters, `test`, `check`, `build`.

## Phase 4 — Policy and Kaizen
Rule registry, ownership/boundaries, complexity/structure/Git hygiene, security integrations, baseline fingerprints, ratchet, `kaizen`, `commit-gate`.

## Phase 5 — Full verification
Task graph, bounded parallel execution, `verify`, reports, Git diff integration.

## Phase 6 — Agent readiness
AGENTS template, context packet, validation/report, policy and baseline protections.

## Phase 7 — CI and release
GitHub Actions templates, cross-platform builds, release checks, config migrations, packaging.

## Prioritization
Do not start with advanced AST analysis, perfect affected-test selection, or MCP. First make detection, execution, diagnostics, and gates trustworthy.
