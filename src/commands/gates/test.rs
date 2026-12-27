//! `repoctl test` — run tests with `--changed`/`--all` support.

use crate::commands::gates::shared::{run_task_list, select_test_tasks};
use crate::commands::{emit, finish_run, show_run, Context};
use crate::error::{Result, EXIT_OK};
use crate::model::{OutputFormat, RunStatus};

pub fn test(
    ctx: &Context,
    _changed_only: bool,
    all: bool,
    format: OutputFormat,
    verbose: bool,
    quiet: bool,
    no_color: bool,
) -> Result<i32> {
    let changed = if all {
        None
    } else {
        Some(ctx.git_report(None)?.all_changed_paths())
    };
    let (tasks, full, reason) = select_test_tasks(ctx, changed.as_deref());
    let results = run_task_list(ctx, "test", tasks)?;
    let mut report = finish_run("test", ctx, results, Vec::new());
    if format == OutputFormat::Human {
        emit(format!("test selection: {reason}"), quiet);
    }
    let code = show_run(&report, format, verbose, quiet, no_color)?;
    report.status = if code == EXIT_OK {
        RunStatus::Passed
    } else {
        RunStatus::Failed
    };
    let _ = full;
    Ok(code)
}
