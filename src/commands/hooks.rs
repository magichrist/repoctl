//! `repoctl hooks` — opt-in local Git hook management.
//!
//! Hooks are never installed automatically. Generated scripts only run
//! `repoctl commit-gate` / `repoctl verify`; they never stage, commit, push,
//! publish, or mutate baselines.

use std::fs;
use std::path::{Path, PathBuf};

use crate::commands::{emit, emit_error, Context};
use crate::error::{RepoctlError, Result, EXIT_OK, EXIT_POLICY};
use crate::git;
use crate::model::OutputFormat;

const MARKER: &str = "# managed by repoctl";
const VERSION: &str = "# repoctl-hook:v1";

const PRE_COMMIT: &str =
    "#!/bin/sh\n# managed by repoctl\n# repoctl-hook:v1\nexec repoctl commit-gate\n";
const PRE_PUSH: &str = "#!/bin/sh\n# managed by repoctl\n# repoctl-hook:v1\nexec repoctl verify\n";

const HOOKS: [(&str, &str); 2] = [("pre-commit", PRE_COMMIT), ("pre-push", PRE_PUSH)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HooksAction {
    Install { force: bool },
    Status,
    Uninstall,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HookState {
    name: &'static str,
    path: PathBuf,
    managed: bool,
    exists: bool,
    executable: bool,
}

pub fn hooks(ctx: &Context, action: HooksAction, format: OutputFormat, quiet: bool) -> Result<i32> {
    if !git::is_git_repo(&ctx.root) {
        return Err(RepoctlError::UnsupportedProject(
            "hooks requires a Git repository".into(),
        ));
    }
    let dir = hooks_dir(&ctx.root)?;
    let states = inspect(&dir)?;
    let failed = match action {
        HooksAction::Install { force } => install(&states, force, format, quiet)?,
        HooksAction::Status => false,
        HooksAction::Uninstall => uninstall(&states, format, quiet)?,
    };
    emit(render(&inspect(&dir)?, action, format), quiet);
    if failed {
        return Ok(EXIT_POLICY);
    }
    Ok(EXIT_OK)
}

fn install(states: &[HookState], force: bool, format: OutputFormat, quiet: bool) -> Result<bool> {
    let mut failed = false;
    for state in states {
        if state.exists && !state.managed && !force {
            emit_error(format!(
                "  [FAIL] {}: existing hook is not managed by repoctl (use --force to replace)",
                state.name
            ));
            failed = true;
            continue;
        }
        let replaced = state.exists && !state.managed;
        let script = HOOKS
            .iter()
            .find(|(name, _)| *name == state.name)
            .map(|(_, body)| *body)
            .expect("hook name comes from HOOKS");
        write_hook(&state.path, script)?;
        if format == OutputFormat::Human && !quiet {
            let suffix = if replaced {
                " (--force replaced foreign hook)"
            } else {
                ""
            };
            emit(format!("  [PASS] {}: installed{suffix}", state.name), true);
        }
    }
    Ok(failed)
}

fn uninstall(states: &[HookState], format: OutputFormat, quiet: bool) -> Result<bool> {
    for state in states {
        if state.exists && state.managed {
            fs::remove_file(&state.path)?;
        } else if format == OutputFormat::Human && !quiet && state.exists {
            emit(
                format!("  [SKIP] {}: not managed by repoctl; preserved", state.name),
                true,
            );
        }
    }
    Ok(false)
}

fn hooks_dir(root: &Path) -> Result<PathBuf> {
    let raw = git::run_git(root, &["rev-parse", "--git-path", "hooks"])?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(RepoctlError::Configuration(
            "could not resolve Git hooks directory".into(),
        ));
    }
    let path = Path::new(trimmed);
    Ok(if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    })
}

fn inspect(dir: &Path) -> Result<Vec<HookState>> {
    let mut out = Vec::new();
    for (name, _) in HOOKS {
        let path = dir.join(name);
        let exists = path.is_file();
        let content = if exists {
            fs::read_to_string(&path).unwrap_or_default()
        } else {
            String::new()
        };
        let managed = content.contains(MARKER) && content.contains(VERSION);
        #[cfg(unix)]
        let executable = {
            use std::os::unix::fs::PermissionsExt;
            fs::metadata(&path)
                .map(|m| m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        };
        #[cfg(not(unix))]
        let executable = exists;
        out.push(HookState {
            name,
            path,
            managed,
            exists,
            executable,
        });
    }
    Ok(out)
}

fn write_hook(path: &Path, script: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, script)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path)?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms)?;
    }
    Ok(())
}

fn render(states: &[HookState], action: HooksAction, format: OutputFormat) -> String {
    if format == OutputFormat::Json {
        #[derive(serde::Serialize)]
        struct HookRow<'a> {
            name: &'a str,
            installed: bool,
            managed: bool,
            executable: bool,
        }
        #[derive(serde::Serialize)]
        struct HooksReport<'a> {
            action: &'a str,
            hooks: Vec<HookRow<'a>>,
        }
        let action_label = match action {
            HooksAction::Install { .. } => "install",
            HooksAction::Status => "status",
            HooksAction::Uninstall => "uninstall",
        };
        let report = HooksReport {
            action: action_label,
            hooks: states
                .iter()
                .map(|s| HookRow {
                    name: s.name,
                    installed: s.exists,
                    managed: s.managed,
                    executable: s.executable,
                })
                .collect(),
        };
        return serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into());
    }
    let mut lines = vec!["Git hooks:".to_string()];
    for state in states {
        let status = if !state.exists {
            "[SKIP] not installed".to_string()
        } else if state.managed {
            if state.executable {
                "[PASS] installed (managed by repoctl)".to_string()
            } else {
                "[FAIL] installed but not executable".to_string()
            }
        } else {
            "[FAIL] foreign hook (preserved)".to_string()
        };
        lines.push(format!("  {status}: {}", state.name));
    }
    lines.join("\n")
}
