# Kaizen

## Purpose
Kaizen is Repoctl's repository-specific quality and hygiene engine. It complements language tools and must not duplicate their generic checks.

## Rule definition
Every rule has stable ID, category, severity, explanation, detection method, remediation, supported languages/file classes, and baseline eligibility.

## Initial categories
- Structure: accidental files, misplaced modules, oversized directories, generated files in source.
- Source: complexity, excessive file/function size, suspicious patterns, prohibited APIs.
- Architecture: forbidden imports, dependency direction, cycles, ownership violations.
- Documentation: missing public API docs, stale references, config/schema drift.
- Git: secrets, accidental binaries, prohibited files, commit message format/length.
- Security: secret scans, insecure patterns, dependency audits.
- Invariants: repository-specific executable rules.

## Sensible thresholds
Treat function length as a signal, not an absolute law. Scope string-length checks by syntax/file type; long SQL, templates, URLs, fixtures, and generated data may be legitimate. Exclude generated/vendor code from size rules. Permit justified, scoped exceptions.

## Ratchet
- Existing baseline violations may remain temporarily.
- New violations fail according to policy/severity.
- Fixing a violation removes it from the next baseline.
- Baselines cannot silently increase.
- Critical security findings fail by default even if previously known.
- Baseline refresh is explicit, reviewable, and separate from normal checks.

## Incremental behavior
Changed-file checks are appropriate for local speed. Dependency graph, global config, architecture, public API, and baseline changes may require whole-project analysis.

## Reports
Human and JSON reports include rule ID, severity, path, message, rationale, remediation, and baseline status.
