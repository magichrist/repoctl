# CLI

## Primary commands
| Command | Meaning |
|---|---|
| `repoctl init` | Initialize `.repoctl/` and starter `AGENTS.md` |
| `repoctl detect` | Detect languages, manifests, workspaces, toolchains |
| `repoctl inspect` | Summarize project structure and active policy |
| `repoctl doctor` | Check Repoctl and required tools |
| `repoctl test` | Run tests; support `--changed` and `--all` |
| `repoctl check` | Format check, lint, type check, fast static checks |
| `repoctl build` | Build detected targets |
| `repoctl verify` | Full configured verification |
| `repoctl commit-gate` | Validate pending Git changes before commit |
| `repoctl kaizen` | Hygiene and quality ratchet |
| `repoctl agent` | Print concise agent context; `--validate`, `--report` |
| `repoctl release` | Check release readiness; never publish automatically |

## Semantics
- `test`: run a reliable affected subset where possible; otherwise fall back to the full relevant suite. `--all` forces full suites.
- `check`: non-mutating format checks, lint, type checking, configuration validation.
- `verify`: full tests, build, architecture, security, docs consistency, strict Kaizen.
- `commit-gate`: inspect staged and unstaged diffs separately; scan secrets/prohibited files; validate message if supplied; run affected tests and changed-file policies; enforce ratchet. It does not create the commit.
- `kaizen`: evaluate repository rules against baseline. Baseline refresh must be explicit and reviewed.
- `agent`: compact context packet or machine-readable report.
- `release`: full verification, version/changelog checks, clean-tree check, package validation. No push/tag/publish in v1.

## Output and exit codes
Human output by default; `--format json` for machine output. Support `--quiet`, `--verbose`, `--no-color`. Suggested exit codes: 0 success, 1 policy/check failure, 2 usage/config error, 3 required tool missing, 4 tool execution failure, 5 internal error, 130 interrupted.
