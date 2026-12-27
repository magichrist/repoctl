# Workflows and Gates

## Development loop
Inspect → Plan → Implement → Focused tests → Check → Kaizen/change policies → Review diff → Commit gate.

## `test`
Run affected tests only when mapping is reliable; otherwise fall back to the full relevant suite. Always state what ran and what did not.

## `check`
Non-mutating formatter checks, lint, type checking, and configuration validation.

## `verify`
Authoritative full gate:
1. config/toolchain validation;
2. format checks;
3. lint;
4. type checking;
5. complete tests;
6. build where configured;
7. architecture/ownership;
8. security/dependency checks;
9. documentation consistency;
10. strict Kaizen ratchet.

## `commit-gate`
1. Inspect staged and unstaged diffs separately.
2. Scan secrets and prohibited artifacts.
3. Validate a supplied commit message.
4. Run changed-file invariants and architecture checks.
5. Run affected tests, falling back when mapping is uncertain.
6. Reject new baseline violations.
7. Report skipped checks and reasons.
It validates but does not create the commit.

## `release`
Run full verify, check version/changelog/working tree, audit dependencies, and validate build/package. Never publish or push in v1.

## Failure behavior
Missing required tool = failure with instructions. Missing optional tool = explicit warning/skip. Nonzero process exit or timeout = failure. Cancellation cleans up child processes. Never imply unsupported or unconfigured language checks passed.
