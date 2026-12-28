use std::fs;
use std::time::{Duration, Instant};

use repoctl::error::ErrorClass;
use repoctl::execution::runner::{run_one, run_tasks};
use repoctl::model::{Requirement, Task, TaskStatus};

#[cfg(unix)]
use crate::common::is_alive;
use crate::common::{argv_task, shell_args, shell_task, tool};

fn temp_root() -> tempfile::TempDir {
    tempfile::tempdir().expect("create temp root")
}

#[cfg(unix)]
#[test]
fn argv_only_execution_never_interpolates_shell() {
    let root = temp_root();
    let args = [
        "hello; touch pwned",
        "$HOME",
        "$(touch pwned2)",
        "a & b | c > out",
        "üñîcode spaced",
    ];
    // `/bin/echo` prints literal arguments, proving no shell interpretation.
    let mut argv = vec!["/bin/echo"];
    argv.extend_from_slice(&args);
    let task = argv_task("argv:.:echo", &argv);

    let result = run_one(root.path(), &task).expect("run_one");
    assert_eq!(result.status, TaskStatus::Passed);
    assert_eq!(result.stdout.trim(), args.join(" "));
    assert!(!root.path().join("pwned").exists());
    assert!(!root.path().join("pwned2").exists());
    assert!(!root.path().join("out").exists());
}

#[cfg(unix)]
#[test]
fn exit_code_stdout_stderr_and_diagnostic_tool003() {
    let root = temp_root();
    let script = "printf 'out-line\\n'; printf 'err-line\\n' >&2; exit 7";
    let task = shell_task("sh:.:fail", script);

    let result = run_one(root.path(), &task).expect("run_one");
    assert_eq!(result.status, TaskStatus::Failed);
    assert_eq!(result.exit_code, Some(7));
    assert_eq!(result.stdout, "out-line\n");
    assert_eq!(result.stderr, "err-line\n");
    assert_eq!(result.diagnostics.len(), 1);
    let diag = &result.diagnostics[0];
    assert!(
        diag.message.contains("failed with exit code 7"),
        "{}",
        diag.message
    );
    assert_eq!(diag.class, ErrorClass::ToolFailure);
    assert!(diag.message.contains('7'), "{}", diag.message);
    assert!(diag.message.contains("err-line"), "{}", diag.message);
}

#[cfg(unix)]
#[test]
fn timeout_terminates_child_and_grandchild() {
    let root = temp_root();
    let script = "echo $$ > shell.pid; sleep 30 & echo $! > sleep.pid; wait";
    let mut task = argv_task("sh:.:timeout", &["/bin/sh", "-c", script]);
    task.timeout_secs = 1;

    let start = Instant::now();
    let result = run_one(root.path(), &task).expect("run_one");
    assert_eq!(result.status, TaskStatus::Failed);
    assert_eq!(result.exit_code, None);
    assert!(result.diagnostics[0].message.contains("timed out after 1s"));
    assert!(
        start.elapsed() < Duration::from_secs(8),
        "timeout took too long"
    );

    for pid_file in ["shell.pid", "sleep.pid"] {
        let text = fs::read_to_string(root.path().join(pid_file)).expect("pid file");
        let pid: u32 = text.trim().parse().expect("numeric pid");
        let mut alive = is_alive(pid);
        for _ in 0..40 {
            if !alive {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            alive = is_alive(pid);
        }
        assert!(!alive, "process {pid} from {pid_file} survived timeout");
    }
}

#[test]
fn missing_required_tool_fails_with_tool001_and_install_hint() {
    let root = temp_root();
    let mut task = argv_task("missing:.:required", &["repoctl-missing-tool-xyz"]);
    task.tool = Some(tool(
        "missing-tool",
        "repoctl-missing-tool-xyz",
        Requirement::Required,
        "Install widget via `brew install widget`.",
    ));

    let result = run_one(root.path(), &task).expect("run_one");
    assert_eq!(result.status, TaskStatus::Failed);
    assert_eq!(result.exit_code, None);
    let diag = &result.diagnostics[0];
    assert!(
        diag.message.contains("was not found in PATH"),
        "{}",
        diag.message
    );
    assert_eq!(diag.class, ErrorClass::MissingTool);
    assert_eq!(diag.severity, repoctl::error::Severity::Critical);
    assert!(diag
        .remediation
        .as_deref()
        .unwrap_or("")
        .contains("brew install widget"));
}

#[test]
fn missing_optional_and_unavailable_tools_are_skipped_tool002() {
    let root = temp_root();

    let mut optional = argv_task("missing:.:optional", &["repoctl-missing-tool-xyz"]);
    optional.requirement = Requirement::Optional;
    optional.tool = Some(tool(
        "missing-tool",
        "repoctl-missing-tool-xyz",
        Requirement::Optional,
        "Install widget.",
    ));
    let result = run_one(root.path(), &optional).expect("run_one");
    assert_eq!(result.status, TaskStatus::Skipped);
    assert_eq!(result.exit_code, None);
    assert!(result.diagnostics[0].message.contains("Optional tool"));
    assert!(result.diagnostics[0].skipped);

    let mut skipped = Task::skipped(
        "js:.:typecheck",
        repoctl::model::TaskKind::Typecheck,
        "JS typecheck",
        Some(repoctl::model::Language::JavaScript),
        "No typechecker configured for JavaScript",
    );
    skipped.requirement = Requirement::Unavailable;
    let result = run_one(root.path(), &skipped).expect("run_one");
    assert_eq!(result.status, TaskStatus::Skipped);
    assert!(result.diagnostics[0]
        .message
        .contains("No typechecker configured for JavaScript"));
}

#[cfg(unix)]
#[test]
fn explicit_working_directory_is_confined_to_root() {
    let root = temp_root();
    let subdir = root.path().join("sub dir/üñîcode");
    fs::create_dir_all(&subdir).expect("create subdir");

    let task = Task::new(
        "cwd:.:pwd",
        repoctl::model::TaskKind::Custom("pwd".to_string()),
        "pwd",
        vec!["/bin/pwd".to_string()],
        Some("sub dir/üñîcode".to_string()),
        Requirement::Required,
        None,
        None,
    );
    let result = run_one(root.path(), &task).expect("run_one");
    assert_eq!(result.status, TaskStatus::Passed);
    assert_eq!(
        result.stdout.trim(),
        fs::canonicalize(&subdir).unwrap().display().to_string()
    );

    let mut escape = argv_task("cwd:.:escape", &["/bin/pwd"]);
    escape.cwd = Some("../outside".to_string());
    let err = run_tasks(root.path(), &[escape], 1).unwrap_err();
    assert!(matches!(
        err,
        repoctl::error::RepoctlError::Configuration(_)
    ));

    let outside = tempfile::tempdir().expect("outside dir");
    std::os::unix::fs::symlink(outside.path(), root.path().join("escape-link")).expect("symlink");
    let mut symlink_escape = argv_task("cwd:.:symlink-escape", &["/bin/pwd"]);
    symlink_escape.cwd = Some("escape-link".to_string());
    let err = run_tasks(root.path(), &[symlink_escape], 1).unwrap_err();
    assert!(matches!(
        err,
        repoctl::error::RepoctlError::Configuration(_)
    ));
}

#[test]
fn task_env_overrides_clean_environment() {
    let root = temp_root();
    let key = "REPOCTL_TEST_ENV_SENTINEL_7B2";
    std::env::set_var(key, "should-not-leak");
    let script = if cfg!(unix) {
        format!("printf '%s' \"${{{key}:-unset}}\"")
    } else {
        format!("if defined {key} (echo %{key}%) else (echo unset)")
    };
    let argv = shell_args(&script);
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();

    let clean = argv_task("env:.:clean", &refs);
    let mut explicit = argv_task("env:.:explicit", &refs);
    explicit
        .env
        .insert(key.to_string(), "explicit-value".to_string());

    let results = run_tasks(root.path(), &[clean, explicit], 2).expect("run_tasks");
    std::env::remove_var(key);

    assert_eq!(results[0].status, TaskStatus::Passed);
    assert_eq!(results[0].stdout.trim(), "unset");
    assert_eq!(results[1].status, TaskStatus::Passed);
    assert_eq!(results[1].stdout.trim(), "explicit-value");
}

#[cfg(unix)]
#[test]
fn bounded_concurrency_preserves_deterministic_order() {
    let root = temp_root();
    let tasks: Vec<Task> = (0..6)
        .map(|i| shell_task(&format!("parallel:.:{i}"), "sleep 0.2"))
        .collect();

    let start = Instant::now();
    let results = run_tasks(root.path(), &tasks, 3).expect("run_tasks");
    let elapsed = start.elapsed();
    assert_eq!(results.len(), tasks.len());
    for (i, result) in results.iter().enumerate() {
        assert_eq!(result.task_id, format!("parallel:.:{i}"));
        assert_eq!(result.status, TaskStatus::Passed);
    }
    assert!(elapsed < Duration::from_millis(1300), "elapsed {elapsed:?}");

    // max_parallel=0 clamps to 1 and remains serial.
    let start = Instant::now();
    let serial = run_tasks(root.path(), &tasks, 0).expect("run_tasks");
    assert!(start.elapsed() >= Duration::from_millis(900));
    assert_eq!(serial.len(), tasks.len());
    for (i, result) in serial.iter().enumerate() {
        assert_eq!(result.task_id, format!("parallel:.:{i}"));
    }
}

#[cfg(unix)]
#[test]
fn tool_version_is_probed_at_most_once_per_tool() {
    let root = temp_root();
    let script = root.path().join("fake_tool.sh");
    let counter = root.path().join("probe.count");
    let script_body = format!(
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  echo probe >> '{}'\n  echo 'fake-tool 1.2.3'\n  exit 0\nfi\nexit 0\n",
        counter.display()
    );
    fs::write(&script, script_body).expect("write fake tool");
    let mut perms = fs::metadata(&script).expect("metadata").permissions();
    use std::os::unix::fs::PermissionsExt;
    perms.set_mode(0o755);
    fs::set_permissions(&script, perms).expect("chmod");

    let mut fake = tool(
        "fake-tool",
        &script.display().to_string(),
        Requirement::Required,
        "Install fake-tool.",
    );
    fake.language = Some(repoctl::model::Language::Rust);

    let mut t1 = argv_task("fake:.:one", &[&script.display().to_string(), "one"]);
    let mut t2 = argv_task("fake:.:two", &[&script.display().to_string(), "two"]);
    t1.tool = Some(fake.clone());
    t2.tool = Some(fake);

    let results = run_tasks(root.path(), &[t1, t2], 2).expect("run_tasks");
    assert_eq!(results[0].status, TaskStatus::Passed);
    assert_eq!(results[1].status, TaskStatus::Passed);
    assert_eq!(results[0].tool_version.as_deref(), Some("fake-tool 1.2.3"));
    assert_eq!(results[1].tool_version.as_deref(), Some("fake-tool 1.2.3"));
    let probes = fs::read_to_string(&counter).expect("probe counter");
    assert_eq!(
        probes.lines().count(),
        1,
        "version was probed more than once"
    );
}

#[test]
fn run_tasks_collects_normal_failures_without_returning_err() {
    let root = temp_root();
    let pass = shell_task("mix:.:pass", "exit 0");
    let fail = shell_task("mix:.:fail", "exit 2");
    let mut skipped = argv_task("mix:.:skip", &["repoctl-missing-tool-xyz"]);
    skipped.requirement = Requirement::Optional;

    let results = run_tasks(root.path(), &[pass, fail, skipped], 2).expect("run_tasks");
    assert_eq!(
        results.iter().map(|r| r.status).collect::<Vec<_>>(),
        vec![TaskStatus::Passed, TaskStatus::Failed, TaskStatus::Skipped]
    );
}

#[cfg(unix)]
#[test]
fn relative_local_executable_is_resolved_against_cwd() {
    let root = temp_root();
    let dir = root.path().join("tools");
    fs::create_dir_all(&dir).expect("create tools dir");
    let script = dir.join("local_tool.sh");
    fs::write(&script, "#!/bin/sh\nprintf 'local-ok'\n").expect("write script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script, perms).unwrap();
    }
    let mut task = argv_task("local:.:run", &["./tools/local_tool.sh"]);
    task.cwd = Some(".".to_string());
    let result = run_one(root.path(), &task).expect("run_one");
    assert_eq!(result.status, TaskStatus::Passed);
    assert_eq!(result.stdout, "local-ok");
}

#[test]
fn empty_task_list_returns_empty_results() {
    let root = temp_root();
    assert!(run_tasks(root.path(), &[], 4).unwrap().is_empty());
}
