# Architecture

## System layers
1. CLI (`clap`)
2. Project discovery: filesystem scanner, manifest detectors, language classifier, workspace model
3. Configuration: schema/version validation, defaults, overrides, path exclusions
4. Execution engine: task graph, tool resolver, subprocess runner, timeouts, cancellation, diagnostics
5. Language adapters: Python, JavaScript, TypeScript, Rust
6. Policy engine: invariants, architecture/ownership, Git, documentation, source and structure
7. Kaizen: rule registry, baseline, ratchet, reports
8. Agent interface: context, workflow guidance, validation, reports
9. Integrations: Git, CI output, JSON/Markdown/SARIF reports

## Suggested Rust source layout
```text
src/
  main.rs
  cli/{mod.rs,commands/}
  project/{mod.rs,scanner.rs,detector.rs,model.rs}
  config/{mod.rs,load.rs,schema.rs,migrate.rs}
  execution/{mod.rs,runner.rs,task.rs,output.rs}
  adapters/{mod.rs,python.rs,javascript.rs,typescript.rs,rust.rs}
  policy/{mod.rs,architecture.rs,invariants.rs,git.rs,structure.rs}
  kaizen/{mod.rs,registry.rs,baseline.rs,ratchet.rs,report.rs}
  agent/{mod.rs,context.rs,report.rs}
  git/
  report/
  error.rs
tests/{cli/,detection/,config/,adapters/,fixtures/}
```
Start as one Cargo package with clear modules. Split into a workspace only when independent crates provide real value.

## Core models
`Project`, `Language`, `DetectionEvidence`, `Tool`, `Task`, `Diagnostic`, `PolicyResult`, `BaselineEntry`, and `RunReport`.

## Execution contract
- Invoke tools using argument arrays, not shell-interpolated strings.
- Use explicit working directories and bounded concurrency.
- Capture stdout, stderr, exit status, duration, and tool version.
- Support timeout and cancellation.
- Missing required executable is a failure; optional missing tools are explicitly skipped with a warning.
- Do not execute project scripts during passive `detect`, `inspect`, or `doctor`.
- Commands that execute project-defined scripts must make that clear.
- Keep output deterministic and machine-readable.

## Error classes
Configuration, missing tool, unsupported project, tool failure, policy violation, internal error, cancellation. Define stable exit codes and diagnostic IDs.
