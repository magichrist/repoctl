//! `repoctl init` — create a starter `AGENTS.md` without touching
//! `.repoctl/` or any other project files. Existing files are preserved
//! unless `--force` is given.

use std::path::Path;

use crate::commands::emit;
use crate::error::{Result, EXIT_OK};
use crate::model::OutputFormat;

#[derive(Debug)]
pub struct InitReport {
    pub root: String,
    pub created: Vec<String>,
    pub conflicts: Vec<String>,
    pub preserved: Vec<String>,
}

const STARTER_AGENTS: &str = r#"# Agent Instructions — repoctl

## Before changing code
1. Run `repoctl agent` and read this file plus `docs/ownership.yaml` and
   `docs/invariants.md`.
2. Identify affected modules and propose a concise plan.

## During implementation
- Modify the canonical owner; avoid duplicate implementations.
- Add/update tests in `tests/` for behavior changes.
- Do not weaken policies or edit baseline files to make checks pass.
- Never silently skip missing required tools; report skipped checks honestly.

## Before completion
1. Run focused tests (`repoctl test --all` or your repo's test command).
2. Run `repoctl check` and `repoctl commit-gate -m "<message>"`.
3. Inspect the complete Git diff.
4. Report changed files, checks/results, skipped checks, and remaining risks.

For broad or release-impacting changes, run `repoctl verify`.

---

## Commit message format

Use conventional commits:

```
type(scope): subject
```

- `type`: one of `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`,
  `build`, `ci`, `chore`, `revert`.
- `scope`: the affected area (e.g. `cli`, `config`, `adapters`, `policy`,
  `kaizen`, `git`, `agent`, `report`).
- `subject`: imperative mood, max 72 characters, no trailing period.
- Body (optional): one blank line after the subject, then explain **what**
  changed and **why**.

Examples:
```
feat(cli): add --changed flag to test command
fix(policy): resolve lifetime bug in brace matcher
docs(agents): document PR checklist and commit format
```

## Pull request message format

Use the same conventional-commit style as the title:

```
<type>(<scope>): <subject>
```

Follow the title with a blank line and a description covering:
- What the PR changes.
- Why it changes it.
- How it was tested (`repoctl test`, `repoctl check`, `repoctl commit-gate`).
- Any linked issue.

Example PR title:
```
feat(gates): honor workflow task ordering
```

Example PR body:
```
Honor the optional custom task order in verification gates so teams can
define their own gate sequences.

- Reorders tasks by workflow name before topological sort.
- Unknown workflow names fall back to built-in defaults.
- Added tests covering order, cycle detection, and fallback.

Fixes #12
```

## PR checklist

Before opening a pull request, confirm every item:

- [ ] Branch is based on the latest default branch.
- [ ] Commit messages follow `type(scope): subject` format.
- [ ] Test suite passes (`repoctl test --all` or your repo's test command).
- [ ] `repoctl check` passes on the changed code.
- [ ] `repoctl commit-gate -m "<message>"` passes.
- [ ] Policies / baseline were not weakened to make checks pass.
- [ ] Tests were added or updated for the behavior change.
- [ ] Complete Git diff was inspected.
- [ ] PR title and body follow the format above.

## How to create a pull request

1. Create a feature branch from the default branch:
   ```sh
   git checkout main
   git pull
   git checkout -b feat/your-feature-name
   ```
2. Implement your change, following the "During implementation" section above.
3. Commit with a conventional message:
   ```sh
   git add -A
   git commit -m "feat(scope): your subject"
   ```
4. Push the branch:
   ```sh
   git push origin feat/your-feature-name
   ```
5. Open a pull request against the default branch.
6. Fill in the PR title and body using the format above.
7. Complete the PR checklist and request review.

## How to pull / update a branch

To update your feature branch with the latest default branch:

```sh
git checkout main
git pull
git checkout feat/your-feature-name
git merge main   # or: git rebase main
```

Resolve any conflicts, re-run the test suite, then push again.
"#;

pub fn init(root: &Path, force: bool, format: OutputFormat, quiet: bool) -> Result<i32> {
    let path = root.join("AGENTS.md");

    if path.exists() && !force {
        return Err(crate::error::RepoctlError::Configuration(
            "init aborted: existing file preserved (use --force to overwrite): AGENTS.md"
                .to_string(),
        ));
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, STARTER_AGENTS)?;

    match format {
        OutputFormat::Json => {
            #[derive(serde::Serialize)]
            struct Report {
                created: Vec<String>,
            }
            emit(
                serde_json::to_string_pretty(&Report {
                    created: vec!["AGENTS.md".to_string()],
                })
                .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))?,
                quiet,
            );
        }
        OutputFormat::Sarif | OutputFormat::Human => {
            emit("Initialized AGENTS.md".to_string(), quiet);
        }
    }

    Ok(EXIT_OK)
}
