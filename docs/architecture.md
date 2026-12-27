# Repository Architecture

Implements `repoctl_plan/plans/02-architecture.md` as a single Cargo package with clear module
boundaries. Shared contracts live in `src/model.rs`, `src/error.rs`, and `src/config/schema.rs`.

| Layer | Modules | Responsibility |
|---|---|---|
| CLI | `src/cli`, `src/main.rs` | `clap` command parsing, global flags, exit code |
| Orchestration | `src/commands` | Composition of all 12 commands, task selection, reporting |
| Project discovery | `src/project` | Filesystem scan, `.gitignore`, file classification, manifests/workspaces, detection evidence |
| Configuration | `src/config` | Versioned v1 schemas, validation, v0 migration, defaults |
| Execution | `src/execution` | Task ordering, bounded subprocess runner, timeouts, cancellation, diagnostics |
| Language adapters | `src/adapters` | Python, JavaScript, TypeScript, Rust tool/task descriptors |
| Policy | `src/policy` | Structure, complexity, architecture/ownership, invariants, Git/secrets |
| Kaizen | `src/kaizen` | Rule registry, baseline fingerprints, ratchet, reports |
| Git | `src/git` | Read-only status/diff parsing, root discovery |
| Agent | `src/agent` | Context packet, validation, policy/baseline protections |
| Reporting | `src/report` | Human, JSON, and SARIF 2.1.0 output |

## Execution contract

- Subprocesses use argument arrays only (`Command::new(...).args(...)`); never shell interpolation.
- Explicit working directories, bounded concurrency (`workflow.max_parallel_tasks`), per-task timeouts,
  and child cleanup on timeout/cancellation.
- Missing required tools fail with `ErrorClass::MissingTool` (`TOOL001`, exit 3); optional missing tools
  are reported as skipped with a reason, never as passed.
- Passive commands (`detect`, `inspect`, `doctor`) never execute project scripts; only `--version` probes
  are used for tool discovery.

## Stable exit codes

`0` success · `1` policy/check failure · `2` usage/config error · `3` required tool missing ·
`4` tool execution failure · `5` internal error · `130` interrupted.
