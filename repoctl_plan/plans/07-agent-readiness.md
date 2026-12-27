# Agent Readiness

## Goal
Any coding agent should understand project constraints, identify relevant modules/tests, execute the correct gates, and report evidence without loading the entire repository into context.

## Root `AGENTS.md`
Keep it concise and human-readable. Include project/language overview, instruction to read relevant `.repoctl` policies, ownership/invariants, exact commands, test requirements, prohibited shortcuts, policy/baseline protections, and completion-report format. Link to detailed docs instead of duplicating them.

## `repoctl agent`
Default output: compact context packet containing detected languages/packages, relevant config/policy paths, ownership summary, key invariants, available commands/missing tools, Git status/changed paths, and recommended checks.

Options: `--validate`, `--report`, `--format json`.

## Safety
Agents may read config and run approved checks. They must not modify policies or baseline by default. Policy changes require explanation and human review. Agents cannot bypass failing checks by editing baselines. Skipped checks must be reported as skipped, never passed.

## Agent procedure
1. Run `repoctl agent` and read `AGENTS.md`.
2. Read relevant ownership and invariant docs.
3. Identify affected packages and propose a plan.
4. Make the smallest coherent change.
5. Run focused tests and `repoctl check`.
6. Run `repoctl commit-gate`.
7. Inspect the complete Git diff.
8. Report files changed, checks/results, skipped checks, and residual risks.

Start with provider-neutral Markdown and JSON. MCP/editor integrations can be added later without changing the context/report schema.
