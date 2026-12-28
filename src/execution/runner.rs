//! Subprocess execution engine with bounded concurrency, timeouts, and diagnostics.
//!
//! Commands are always invoked through argument arrays (`Command::new(argv[0])
//! .args(&argv[1..])`) with an explicit working directory resolved inside the
//! project root. No shell is ever involved.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{Diagnostic, ErrorClass, RepoctlError, Result, Severity};
use crate::model::{normalize_path, Requirement, Task, TaskResult, TaskStatus, Tool};

const DEFAULT_TIMEOUT_SECS: u64 = 300;
const VERSION_TIMEOUT_SECS: u64 = 5;
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const STDIO_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_PARALLEL: usize = 16;

#[derive(Default)]
struct VersionCache {
    entries: Mutex<HashMap<(String, String), Option<String>>>,
    /// Serializes version probes so concurrent tasks for the same tool probe once.
    probe_lock: Mutex<()>,
}

/// Run all tasks with bounded concurrency, returning results in task order.
///
/// Normal command failures are collected in `TaskResult`s (with diagnostics),
/// never as `Err`. `Err` is returned only for internal setup errors such as a
/// working directory that escapes the project root. All spawned children are
/// waited for before returning.
pub fn run_tasks(root: &Path, tasks: &[Task], max_parallel: usize) -> Result<Vec<TaskResult>> {
    run_tasks_with_progress(root, tasks, max_parallel, |_| {})
}

/// Like `run_tasks`, but calls `on_result` as each task finishes so callers can
/// stream progress instead of appearing to hang during long tool runs.
pub fn run_tasks_with_progress(
    root: &Path,
    tasks: &[Task],
    max_parallel: usize,
    mut on_result: impl FnMut(&TaskResult),
) -> Result<Vec<TaskResult>> {
    if tasks.is_empty() {
        return Ok(Vec::new());
    }

    // Validate every working directory before spawning anything.
    let cwds: Vec<PathBuf> = tasks
        .iter()
        .map(|task| resolve_cwd(root, task.cwd.as_deref()))
        .collect::<Result<_>>()?;

    let work: Vec<(Task, PathBuf)> = tasks
        .iter()
        .zip(cwds)
        .map(|(task, cwd)| (task.clone(), cwd))
        .collect();
    let root_owned = root.to_path_buf();
    let limit = max_parallel.clamp(1, MAX_PARALLEL).min(work.len());
    let queue = Arc::new(Mutex::new(VecDeque::from_iter(0..work.len())));
    let cache = Arc::new(VersionCache::default());
    let (tx, rx) = mpsc::channel::<(usize, TaskResult)>();

    let mut handles = Vec::with_capacity(limit);
    for _ in 0..limit {
        let queue = Arc::clone(&queue);
        let cache = Arc::clone(&cache);
        let tx = tx.clone();
        let work = work.clone();
        let root = root_owned.clone();
        handles.push(thread::spawn(move || loop {
            let idx = match queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front() {
                Some(idx) => idx,
                None => break,
            };
            let (task, cwd) = &work[idx];
            let result = execute_task(&root, task, cwd, &cache);
            if tx.send((idx, result)).is_err() {
                break;
            }
        }));
    }
    drop(tx);

    let mut slots: Vec<Option<TaskResult>> = vec![None; work.len()];
    for (idx, result) in rx {
        slots[idx] = Some(result.clone());
        on_result(&result);
    }
    for handle in handles {
        let _ = handle.join();
    }

    Ok(slots
        .into_iter()
        .map(|slot| slot.expect("every queued task emits one result"))
        .collect())
}

/// Execute a single task against `root`.
pub fn run_one(root: &Path, task: &Task) -> Result<TaskResult> {
    let cwd = resolve_cwd(root, task.cwd.as_deref())?;
    Ok(execute_task(root, task, &cwd, &VersionCache::default()))
}

/// Resolve a task working directory and ensure it stays within `root`,
/// including when symlinks are present.
fn resolve_cwd(root: &Path, cwd: Option<&str>) -> Result<PathBuf> {
    let base = if root.is_absolute() {
        normalize_path(root)
    } else {
        normalize_path(&std::env::current_dir()?.join(root))
    };
    let root_canonical = base.canonicalize().unwrap_or_else(|_| base.clone());

    let (label, candidate) = match cwd {
        None | Some("") | Some(".") => (".", root_canonical.clone()),
        Some(rel) => {
            let p = Path::new(rel);
            let joined = if p.is_absolute() {
                normalize_path(p)
            } else {
                normalize_path(&root_canonical.join(p))
            };
            if !joined.starts_with(&root_canonical) {
                return Err(RepoctlError::Configuration(format!(
                    "task working directory '{rel}' escapes project root"
                )));
            }
            (rel, joined)
        }
    };

    let resolved = candidate
        .canonicalize()
        .unwrap_or_else(|_| candidate.clone());
    if !resolved.starts_with(&root_canonical) {
        return Err(RepoctlError::Configuration(format!(
            "task working directory '{label}' escapes project root via symlink"
        )));
    }
    Ok(resolved)
}

/// Resolve an executable without shell lookup. Relative paths containing a
/// separator are resolved against the task's working directory.
fn resolve_executable(program: &str, cwd: &Path) -> Option<PathBuf> {
    if program.contains('/') || program.contains('\\') {
        let p = Path::new(program);
        let candidate = if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.join(p)
        };
        let resolved = candidate.canonicalize().ok()?;
        if !resolved.is_file() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if resolved.metadata().ok()?.permissions().mode() & 0o111 == 0 {
                return None;
            }
        }
        Some(resolved)
    } else {
        which::which(program).ok()
    }
}

/// Minimal inherited environment plus explicit task overrides.
fn clean_env(task_env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    for key in [
        "PATH",
        "HOME",
        "TMPDIR",
        "TEMP",
        "TMP",
        "LANG",
        "LC_ALL",
        "USER",
        "LOGNAME",
        "SHELL",
        "SYSTEMROOT",
        "WINDIR",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "COMSPEC",
        "PATHEXT",
    ] {
        if let Ok(value) = std::env::var(key) {
            env.insert(key.to_string(), value);
        }
    }
    for (key, value) in task_env {
        env.insert(key.clone(), value.clone());
    }
    env
}

fn apply_clean_env(cmd: &mut Command, task_env: &BTreeMap<String, String>) {
    cmd.env_clear();
    for (key, value) in clean_env(task_env) {
        cmd.env(key, value);
    }
}

/// Probe the tool's own `--version` (or configured `version_args`) at most once
/// per tool. Never executes a task command or project-defined script.
fn probe_version(tool: &Tool, cache: &VersionCache) -> Option<String> {
    let _guard = cache.probe_lock.lock().unwrap_or_else(|e| e.into_inner());
    let key = (tool.name.clone(), tool.command.clone());
    if let Some(cached) = cache
        .entries
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        return cached.clone();
    }

    let version = resolve_executable(&tool.command, Path::new(".")).and_then(|path| {
        let args = tool
            .version_args
            .clone()
            .unwrap_or_else(|| vec!["--version".to_string()]);
        let mut cmd = Command::new(path);
        cmd.args(&args);
        apply_clean_env(&mut cmd, &BTreeMap::new());
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        spawn_and_wait(cmd, Duration::from_secs(VERSION_TIMEOUT_SECS))
            .ok()
            .and_then(|(status, stdout, stderr, _)| {
                let text = if status.success() { stdout } else { stderr };
                Some(
                    text.lines()
                        .find(|line| !line.trim().is_empty())
                        .unwrap_or("")
                        .trim()
                        .to_string(),
                )
                .filter(|s| !s.is_empty())
            })
    });

    cache
        .entries
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, version.clone());
    version
}

fn drain<R: Read + Send + 'static>(mut reader: R) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = reader.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    rx
}

#[cfg(unix)]
fn kill_process_tree(pid: u32) {
    // The child was started as its own process group leader, so a negative PID
    // terminates grandchildren (e.g. `sh -c 'sleep 60'`) as well.
    let _ = Command::new("kill")
        .args(["-KILL", &format!("-{pid}")])
        .status();
}

#[cfg(not(unix))]
fn kill_process_tree(_pid: u32) {}

/// Spawn `cmd`, capture stdout/stderr, enforce `timeout`, and always reap the
/// child before returning.
fn spawn_and_wait(
    mut cmd: Command,
    timeout: Duration,
) -> Result<(ExitStatus, String, String, bool)> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let _ = timeout;

    let mut child = cmd.spawn()?;
    let pid = child.id();
    let stdout_rx = child
        .stdout
        .take()
        .map(drain)
        .unwrap_or_else(|| mpsc::channel().1);
    let stderr_rx = child
        .stderr
        .take()
        .map(drain)
        .unwrap_or_else(|| mpsc::channel().1);
    let shared = Arc::new(Mutex::new(child));
    let start = Instant::now();

    let status = loop {
        {
            let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(status) = guard.try_wait()? {
                break status;
            }
        }
        if start.elapsed() >= timeout {
            kill_process_tree(pid);
            let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
            let _ = guard.kill();
            break guard.wait()?;
        }
        thread::sleep(POLL_INTERVAL);
    };

    let stdout_bytes = stdout_rx
        .recv_timeout(STDIO_DRAIN_TIMEOUT)
        .unwrap_or_default();
    let stderr_bytes = stderr_rx
        .recv_timeout(STDIO_DRAIN_TIMEOUT)
        .unwrap_or_default();
    let timed_out = start.elapsed() >= timeout;

    Ok((
        status,
        String::from_utf8_lossy(&stdout_bytes).into_owned(),
        String::from_utf8_lossy(&stderr_bytes).into_owned(),
        timed_out,
    ))
}

fn task_timeout(task: &Task) -> Duration {
    Duration::from_secs(if task.timeout_secs == 0 {
        DEFAULT_TIMEOUT_SECS
    } else {
        task.timeout_secs
    })
}

fn tool_name<'a>(task: &'a Task, argv: &'a [String]) -> &'a str {
    task.tool
        .as_ref()
        .map(|t| t.name.as_str())
        .unwrap_or_else(|| argv.first().map(String::as_str).unwrap_or("command"))
}

fn diagnostic(
    class: ErrorClass,
    severity: Severity,
    message: String,
    tool: Option<String>,
    remediation: Option<String>,
    skipped: bool,
) -> Diagnostic {
    Diagnostic {
        class,
        severity,
        message,
        path: None,
        line: None,
        rationale: None,
        remediation,
        baseline_status: None,
        skipped,
        tool,
    }
}

fn install_hint(tool: Option<&Tool>, program: &str) -> Option<String> {
    tool.and_then(|t| {
        if t.install_hint.trim().is_empty() {
            None
        } else {
            Some(t.install_hint.clone())
        }
    })
    .or_else(|| Some(format!("Install '{program}' and ensure it is on PATH.")))
}

fn stderr_tail(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let joined = lines
        .iter()
        .rev()
        .take(10)
        .rev()
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    let trimmed = joined.trim();
    let count = trimmed.chars().count();
    if count <= 2000 {
        trimmed.to_string()
    } else {
        trimmed.chars().skip(count - 2000).collect()
    }
}

fn skipped_result(task: &Task, reason: String, tool: Option<&Tool>) -> TaskResult {
    let tool_name = tool.map(|t| t.name.clone());
    let remediation = tool.and_then(|t| {
        if t.install_hint.trim().is_empty() {
            None
        } else {
            Some(t.install_hint.clone())
        }
    });
    TaskResult {
        task_id: task.id.clone(),
        label: task.label.clone(),
        kind: task.kind.clone(),
        status: TaskStatus::Skipped,
        exit_code: None,
        stdout: String::new(),
        stderr: String::new(),
        duration_ms: 0,
        tool_version: None,
        command: task.command.clone(),
        diagnostics: vec![diagnostic(
            ErrorClass::MissingTool,
            Severity::Low,
            format!("Skipped task '{}': {}", task.label, reason),
            tool_name,
            remediation,
            true,
        )],
    }
}

fn failed_result(
    task: &Task,
    stdout: String,
    stderr: String,
    duration_ms: u64,
    tool_version: Option<String>,
    exit_code: Option<i32>,
    diag: Diagnostic,
) -> TaskResult {
    TaskResult {
        task_id: task.id.clone(),
        label: task.label.clone(),
        kind: task.kind.clone(),
        status: TaskStatus::Failed,
        exit_code,
        stdout,
        stderr,
        duration_ms,
        tool_version,
        command: task.command.clone(),
        diagnostics: vec![diag],
    }
}

fn execute_task(root: &Path, task: &Task, cwd: &Path, cache: &VersionCache) -> TaskResult {
    let _ = root;
    let start = Instant::now();
    let tool_version = task
        .tool
        .as_ref()
        .and_then(|tool| probe_version(tool, cache));

    if let Some(reason) = task.skipped_reason.as_deref() {
        return skipped_result(task, reason.to_string(), task.tool.as_ref());
    }
    if task.requirement == Requirement::Unavailable {
        let reason = task
            .tool
            .as_ref()
            .map(|t| format!("Unavailable: {}", t.purpose))
            .unwrap_or_else(|| "Task is unavailable for this project".to_string());
        return skipped_result(task, reason, task.tool.as_ref());
    }

    let argv = match task.command.as_deref() {
        Some(argv) if !argv.is_empty() => argv,
        _ => {
            return skipped_result(
                task,
                "No command configured for this task".to_string(),
                task.tool.as_ref(),
            )
        }
    };
    let name = tool_name(task, argv).to_string();

    let executable = match resolve_executable(&argv[0], cwd) {
        Some(path) => path,
        None => {
            let required = task.requirement == Requirement::Required
                || matches!(task.tool.as_ref(), Some(t) if t.requirement == Requirement::Required);
            let hint = install_hint(task.tool.as_ref(), &argv[0]);
            if required {
                return failed_result(
                    task,
                    String::new(),
                    String::new(),
                    start.elapsed().as_millis() as u64,
                    tool_version,
                    None,
                    diagnostic(
                        ErrorClass::MissingTool,
                        Severity::Critical,
                        format!(
                            "Required tool '{name}' ('{}') was not found in PATH",
                            argv[0]
                        ),
                        Some(name),
                        hint,
                        false,
                    ),
                );
            }
            return skipped_result(
                task,
                format!(
                    "Optional tool '{name}' ('{}') was not found in PATH",
                    argv[0]
                ),
                task.tool.as_ref(),
            );
        }
    };

    let mut cmd = Command::new(&executable);
    cmd.args(&argv[1..]);
    cmd.current_dir(cwd);
    apply_clean_env(&mut cmd, &task.env);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let outcome = match spawn_and_wait(cmd, task_timeout(task)) {
        Ok(outcome) => outcome,
        Err(err) => {
            return failed_result(
                task,
                String::new(),
                String::new(),
                start.elapsed().as_millis() as u64,
                tool_version,
                None,
                diagnostic(
                    ErrorClass::ToolFailure,
                    Severity::High,
                    format!("Failed to start '{name}': {err}"),
                    Some(name),
                    None,
                    false,
                ),
            )
        }
    };
    let (status, stdout, stderr, timed_out) = outcome;
    let duration_ms = start.elapsed().as_millis() as u64;
    let exit_code = status.code();

    if timed_out {
        let secs = if task.timeout_secs == 0 {
            DEFAULT_TIMEOUT_SECS
        } else {
            task.timeout_secs
        };
        return failed_result(
            task,
            stdout,
            stderr,
            duration_ms,
            tool_version,
            None,
            diagnostic(
                ErrorClass::ToolFailure,
                Severity::High,
                format!("Tool '{name}' timed out after {secs}s and was terminated"),
                Some(name),
                Some("Increase the task timeout or investigate the hanging command.".to_string()),
                false,
            ),
        );
    }

    if !status.success() {
        let tail = stderr_tail(&stderr);
        let message = match exit_code {
            Some(code) if !tail.is_empty() => {
                format!("Tool '{name}' failed with exit code {code}: {tail}")
            }
            Some(code) => format!("Tool '{name}' failed with exit code {code}"),
            None => format!("Tool '{name}' was terminated by a signal: {tail}"),
        };
        return failed_result(
            task,
            stdout,
            stderr,
            duration_ms,
            tool_version,
            exit_code,
            diagnostic(
                ErrorClass::ToolFailure,
                Severity::High,
                message,
                Some(name),
                None,
                false,
            ),
        );
    }

    TaskResult {
        task_id: task.id.clone(),
        label: task.label.clone(),
        kind: task.kind.clone(),
        status: TaskStatus::Passed,
        exit_code,
        stdout,
        stderr,
        duration_ms,
        tool_version,
        command: task.command.clone(),
        diagnostics: Vec::new(),
    }
}
