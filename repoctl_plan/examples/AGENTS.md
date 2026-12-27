# Agent Instructions

Before changing code:
1. Run `repoctl agent` and read relevant project instructions.
2. Read relevant ownership and invariant documentation.
3. Identify affected packages and propose a concise plan.

During implementation:
- Modify the canonical owner; avoid duplicate implementations.
- Add/update tests for behavior changes.
- Do not weaken `.repoctl` policies or edit the baseline to make checks pass.
- Report skipped checks honestly.

Before completion:
1. Run focused tests.
2. Run `repoctl check`.
3. Run `repoctl commit-gate`.
4. Inspect the complete Git diff.
5. Report changed files, checks/results, skipped checks, and remaining risks.
For broad or release-impacting changes, run `repoctl verify`.
