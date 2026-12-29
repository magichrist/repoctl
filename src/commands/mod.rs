//! Command orchestration. Composes discovery, config, execution, policy,
//! Kaizen, Git, agent, and reporting into the flat public CLI.

pub mod gates;
pub mod hooks;
pub mod info;
pub mod init;

use std::path::{Path, PathBuf};

use crate::cli::{Cli, Command};
use crate::config::load;
use crate::config::schema::{Config, Policies, WorkflowFile};
use crate::error::{
    Diagnostic, ErrorClass, RepoctlError, Result, EXIT_OK, EXIT_POLICY, EXIT_TOOL_EXECUTION,
    EXIT_TOOL_MISSING,
};
use crate::model::{
    findings_to_diagnostics, GitDiffReport, OutputFormat, Project, RunReport, RunStatus, Task,
    TaskKind, TaskResult, TaskStatus, ToolStatus,
};
use crate::project;
use crate::report;

pub struct Context {
    pub root: PathBuf,
    pub config: Config,
    pub policies: Policies,
    pub project: Project,
    pub workflow: Option<WorkflowFile>,
}

impl Context {
    pub fn load(root: PathBuf, allow_invalid_config: bool) -> Result<Self> {
        let config_diags = load::validate_config(&root);
        let fatal: Vec<Diagnostic> = config_diags
            .iter()
            .filter(|d| d.class == ErrorClass::Configuration && !d.skipped)
            .cloned()
            .collect();
        if !fatal.is_empty() && !allow_invalid_config {
            let messages: Vec<String> = fatal.iter().map(|d| d.message.clone()).collect();
            return Err(RepoctlError::Configuration(messages.join("; ")));
        }
        let config = load::load_config(&root)?;
        let policies = load::load_policies(&root)?;
        let workflow = load::load_workflow(&root)?;
        let project = if config.detection.enabled {
            project::detect(&root, &config)?
        } else {
            Project {
                root: root.clone(),
                name: config
                    .project
                    .name
                    .clone()
                    .unwrap_or_else(|| root_name(&root)),
                languages: Vec::new(),
                packages: Vec::new(),
                workspaces: Vec::new(),
                files: Vec::new(),
                counts: Default::default(),
                excluded: Vec::new(),
            }
        };
        Ok(Self {
            root,
            config,
            policies,
            project,
            workflow,
        })
    }

    pub fn tool_statuses(&self) -> Vec<ToolStatus> {
        crate::adapters::tool_statuses(&self.project, &self.config)
    }

    pub fn git_report(&self, message: Option<&str>) -> Result<GitDiffReport> {
        crate::git::diff_report(&self.root, message, &self.policies)
    }

    pub fn max_parallel(&self) -> usize {
        self.config.workflow.max_parallel_tasks.clamp(1, 16)
    }
}

fn root_name(root: &Path) -> String {
    root.file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".to_string())
}

pub fn resolve_root(explicit: Option<PathBuf>) -> Result<PathBuf> {
    match explicit {
        Some(path) => {
            let root = crate::model::normalize_path(&path);
            if !root.is_dir() {
                return Err(RepoctlError::Configuration(format!(
                    "root directory does not exist: {}",
                    root.display()
                )));
            }
            Ok(root)
        }
        None => crate::git::find_root(),
    }
}

pub fn dispatch(cli: Cli, format: OutputFormat) -> i32 {
    let no_color = cli.no_color;
    match run_command(cli, format) {
        Ok(code) => code,
        Err(err) => {
            let diag = err.to_diagnostic();
            match report::render_error(&diag, format, no_color) {
                Ok(text) => eprintln!("{text}"),
                Err(_) => eprintln!("error: {err}"),
            }
            err.exit_code()
        }
    }
}

fn run_command(cli: Cli, format: OutputFormat) -> Result<i32> {
    let verbose = cli.verbose;
    let no_color = cli.no_color;
    let quiet = cli.quiet;

    // `init` seeds a starter AGENTS.md on any directory; it does not require a
    // git or `.repoctl` root. Every other command needs a discovered root.
    let root = match &cli.command {
        Command::Init(_) => {
            let path = cli
                .root
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap());
            let root = crate::model::normalize_path(&path);
            if !root.is_dir() {
                return Err(RepoctlError::Configuration(format!(
                    "root directory does not exist: {}",
                    root.display()
                )));
            }
            root
        }
        _ => resolve_root(cli.root.clone())?,
    };

    match cli.command {
        Command::Init(args) => init::init(
            &root,
            args.force,
            args.owner.as_deref(),
            args.seed_baseline,
            format,
            quiet,
        ),
        Command::Detect => {
            let ctx = Context::load(root, false)?;
            emit(report::render_detect(&ctx.project, format)?, quiet);
            Ok(EXIT_OK)
        }
        Command::Inspect => info::inspect(&ctx(root)?, format, quiet, no_color),
        Command::Doctor => info::doctor(&ctx(root)?, format, quiet, no_color),
        Command::Test(args) => gates::test(
            &ctx(root)?,
            args.changed,
            args.all,
            format,
            verbose,
            quiet,
            no_color,
        ),
        Command::Check => gates::check(&ctx(root)?, format, verbose, quiet, no_color),
        Command::Build => gates::build(&ctx(root)?, format, verbose, quiet, no_color),
        Command::Verify => gates::verify(&ctx(root)?, format, verbose, quiet, no_color),
        Command::CommitGate(args) => gates::commit_gate(
            &ctx(root)?,
            args.message.as_deref(),
            args.allow_new_violations,
            args.commit,
            format,
            verbose,
            quiet,
            no_color,
        ),
        Command::Kaizen(args) => info::kaizen(
            &ctx(root)?,
            args.refresh,
            args.prune_fixed,
            args.explain.as_deref(),
            args.strict,
            args.changed,
            format,
            verbose,
            quiet,
            no_color,
        ),
        Command::Agent(args) => info::agent(
            &ctx(root)?,
            args.validate,
            args.report,
            format,
            verbose,
            quiet,
            no_color,
        ),
        Command::Release(args) => gates::release(
            &ctx(root)?,
            args.skip_verify,
            format,
            verbose,
            quiet,
            no_color,
        ),
        Command::Hooks(args) => {
            use crate::cli::HooksCommand;
            let action = match args.command {
                HooksCommand::Install(opts) => hooks::HooksAction::Install { force: opts.force },
                HooksCommand::Status => hooks::HooksAction::Status,
                HooksCommand::Uninstall => hooks::HooksAction::Uninstall,
            };
            hooks::hooks(&ctx(root)?, action, format, quiet)
        }
    }
}

fn ctx(root: PathBuf) -> Result<Context> {
    Context::load(root, false)
}

/// Print human/machine output. With `-q`, omit `[SKIP]` lines while keeping
/// pass/fail results, summaries, and JSON/SARIF payloads intact.
pub fn emit(text: String, quiet: bool) {
    if text.is_empty() {
        return;
    }
    if quiet {
        let kept: Vec<&str> = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("[SKIP]"))
            .collect();
        if kept.is_empty() {
            return;
        }
        println!("{}", kept.join("\n"));
    } else {
        println!("{text}");
    }
}

pub fn emit_error(text: String) {
    if !text.is_empty() {
        eprintln!("{text}");
    }
}

/// Build a normalized `RunReport` for a command that ran a set of tasks.
pub fn finish_run(
    command: &str,
    ctx: &Context,
    mut results: Vec<TaskResult>,
    mut diagnostics: Vec<Diagnostic>,
) -> RunReport {
    for result in &results {
        diagnostics.extend(result.diagnostics.clone());
    }
    let mut unique: Vec<Diagnostic> = Vec::new();
    for diag in diagnostics {
        if !unique.contains(&diag) {
            unique.push(diag);
        }
    }
    diagnostics = unique;
    results.sort_by(|a, b| a.task_id.cmp(&b.task_id));
    crate::execution::task::build_run_report(command, &ctx.root, results, diagnostics)
}

/// Choose the authoritative exit code for a run report.
pub fn run_exit_code(report: &RunReport) -> i32 {
    // Skipped checks are reported but never affect the exit code.
    let blocking = |d: &crate::error::Diagnostic| !d.skipped;
    if report
        .diagnostics
        .iter()
        .any(|d| blocking(d) && d.class == ErrorClass::MissingTool)
    {
        return EXIT_TOOL_MISSING;
    }
    if report.diagnostics.iter().any(|d| {
        blocking(d)
            && (d.class == ErrorClass::ToolFailure
                || (d.class == ErrorClass::Internal
                    && d.severity == crate::error::Severity::Critical))
    }) {
        return EXIT_TOOL_EXECUTION;
    }
    if report.status == RunStatus::Failed
        || report.diagnostics.iter().any(|d| {
            !d.skipped
                && (d.class == ErrorClass::PolicyViolation || d.class == ErrorClass::Configuration)
        })
    {
        return EXIT_POLICY;
    }
    EXIT_OK
}

pub fn show_run(
    report: &RunReport,
    format: OutputFormat,
    verbose: bool,
    quiet: bool,
    no_color: bool,
) -> Result<i32> {
    let text = report::render_run(report, format, verbose, no_color)?;
    emit(text, quiet);
    Ok(run_exit_code(report))
}

pub fn show_run_compact(
    report: &RunReport,
    format: OutputFormat,
    verbose: bool,
    quiet: bool,
    no_color: bool,
) -> Result<i32> {
    let text = report::render_run_compact(report, format, verbose, no_color)?;
    emit(text, quiet);
    Ok(run_exit_code(report))
}

/// Convert Kaizen findings into a deterministic policy task result.
pub fn kaizen_task(
    id: &str,
    label: &str,
    report: &crate::model::KaizenReport,
    required: bool,
) -> TaskResult {
    // Only blocking findings belong in run diagnostics; baselined or excepted
    // violations are already summarized in stdout and must not flood the log.
    let blocking: Vec<_> = report
        .findings
        .iter()
        .filter(|f| {
            f.exception.is_none()
                && !matches!(
                    f.baseline_status,
                    crate::model::BaselineStatus::Baseline | crate::model::BaselineStatus::Fixed
                )
        })
        .cloned()
        .collect();
    let diagnostics = findings_to_diagnostics(&blocking, !report.passed);
    let status = if !report.passed {
        TaskStatus::Failed
    } else {
        TaskStatus::Passed
    };
    TaskResult {
        task_id: id.to_string(),
        label: label.to_string(),
        kind: TaskKind::KaizenStrict,
        status,
        exit_code: if status == TaskStatus::Failed {
            Some(1)
        } else {
            Some(0)
        },
        stdout: format!(
            "new={} baseline={} fixed={}",
            report.new_violations, report.baseline_count, report.fixed_violations
        ),
        stderr: String::new(),
        duration_ms: 0,
        tool_version: None,
        command: None,
        diagnostics: if required { diagnostics } else { Vec::new() },
    }
}

/// A simple synthetic task result used for non-subprocess checks.
pub fn synthetic_result(
    id: &str,
    label: &str,
    kind: TaskKind,
    passed: bool,
    detail: String,
    diagnostics: Vec<Diagnostic>,
) -> TaskResult {
    TaskResult {
        task_id: id.to_string(),
        label: label.to_string(),
        kind,
        status: if passed {
            TaskStatus::Passed
        } else {
            TaskStatus::Failed
        },
        exit_code: Some(if passed { 0 } else { 1 }),
        stdout: detail,
        stderr: String::new(),
        duration_ms: 0,
        tool_version: None,
        command: None,
        diagnostics,
    }
}

pub fn select_tasks(tasks: &[Task], kinds: &[TaskKind]) -> Vec<Task> {
    crate::execution::task::filter_tasks(tasks, kinds)
}
