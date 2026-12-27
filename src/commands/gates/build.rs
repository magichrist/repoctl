//! `repoctl build` — build detected targets.

use crate::commands::gates::shared::run_task_list;
use crate::commands::{finish_run, show_run, Context};
use crate::error::Result;
use crate::model::{OutputFormat, TaskKind};

pub fn build(
    ctx: &Context,
    format: OutputFormat,
    verbose: bool,
    quiet: bool,
    no_color: bool,
) -> Result<i32> {
    let tasks = crate::commands::select_tasks(
        &crate::adapters::tasks(&ctx.project, &ctx.config),
        &[TaskKind::Build],
    );
    let results = run_task_list(ctx, "build", tasks)?;
    let report = finish_run("build", ctx, results, Vec::new());
    show_run(&report, format, verbose, quiet, no_color)
}
