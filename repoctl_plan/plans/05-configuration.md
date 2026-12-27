# Configuration

## Minimal project config
```text
.repoctl/
  config.yaml       # project, detection, paths, tools, agent/workflow preferences
  policies.yaml     # architecture, invariants, complexity, Git, security, docs, Kaizen
  baseline.json     # normalized existing violations
  workflows/
    default.yaml    # optional custom task order; built-in defaults otherwise
```

## `config.yaml` example
```yaml
version: 1
project:
  name: example
  languages: auto
detection:
  enabled: true
  supported: [python, javascript, typescript, rust]
  monorepo: true
  classify_generated: true
paths:
  source: auto
  tests: auto
  exclude: [.git, .venv, venv, node_modules, target, dist, build]
tools:
  python: {formatter: ruff, linter: ruff, typechecker: pyright, tester: pytest}
  javascript: {formatter: prettier, linter: eslint, tester: auto}
  typescript: {formatter: prettier, linter: eslint, typechecker: tsc, tester: auto}
  rust: {formatter: rustfmt, linter: clippy, typechecker: cargo-check, tester: cargo}
agents:
  enabled: true
  instruction_file: AGENTS.md
  require_plan: true
  require_final_verification: true
workflow:
  incremental_tests: true
  full_verification_on_release: true
  max_parallel_tasks: 4
```

## `policies.yaml` example
```yaml
version: 1
architecture:
  ownership_file: docs/ownership.yaml
  reject_circular_dependencies: true
  enforce_boundaries: true
invariants:
  file: docs/invariants.md
  enforce: true
complexity:
  max_cyclomatic: 10
  max_function_lines: 80
  max_file_lines: 800
  exclusions: []
git:
  conventional_commits: true
  max_subject_length: 72
  inspect_staged_and_unstaged: true
  reject_secrets: true
documentation:
  check_public_api: true
  detect_config_drift: true
security:
  secret_scan: true
  dependency_audit: true
  static_analysis: true
kaizen:
  enabled: true
  ratchet: true
  reject_new_violations: true
  strict_on_commit: true
```

Thresholds are starting examples, not universal laws. Allow scoped exceptions with reason, owner, and optional expiry. Avoid broad global suppressions.

## Baseline
`baseline.json` stores normalized findings with stable rule ID, fingerprint, relative path, severity, and first-seen metadata. Never store raw tool logs as baseline state. Baseline changes require an explicit reviewed operation. Critical security findings are not grandfathered by default.

## Configuration behavior
Version schemas; validate before execution; resolve relative paths from repository root; define precedence as CLI flags > project config > built-in defaults; preserve user edits during init; provide migration support. Optional workflow YAML is only needed for custom task sequences.
