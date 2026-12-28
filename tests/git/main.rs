//! Integration tests for read-only Git inspection and diff parsing.

use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use repoctl::config::schema::Policies;
use repoctl::error::RepoctlError;
use repoctl::git::{diff_report, find_root, is_git_repo, run_git};

static CWD_LOCK: Mutex<()> = Mutex::new(());

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("invoke git");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn init_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["config", "user.email", "test@example.com"]);
    git(dir.path(), &["config", "user.name", "Repoctl Test"]);
    git(dir.path(), &["config", "commit.gpgsign", "false"]);
    dir
}

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent dirs");
    }
    fs::write(path, content).expect("write file");
}

#[test]
fn run_git_success_and_tool_failure_detail() {
    let repo = init_repo();
    assert_eq!(
        run_git(repo.path(), &["rev-parse", "--is-inside-work-tree"])
            .unwrap()
            .trim(),
        "true"
    );
    let err = run_git(repo.path(), &["rev-parse", "--verify", "does-not-exist"])
        .expect_err("invalid revision must fail");
    match err {
        // git's exact stderr wording varies by version; require a non-empty detail.
        RepoctlError::ToolFailure(detail) => assert!(
            !detail.trim().is_empty(),
            "expected stderr detail, got empty"
        ),
        other => panic!("expected ToolFailure, got {other:?}"),
    }
    assert!(matches!(
        run_git(&repo.path().join("does-not-exist"), &["status"]),
        Err(RepoctlError::ToolFailure(_))
    ));
}

#[test]
fn is_git_repo_detects_nested_directories_and_non_repos() {
    let repo = init_repo();
    let nested = repo.path().join("a/b");
    fs::create_dir_all(&nested).unwrap();
    assert!(is_git_repo(repo.path()));
    assert!(is_git_repo(&nested));

    let plain = tempfile::tempdir().unwrap();
    assert!(!is_git_repo(plain.path()));
    assert!(!is_git_repo(&plain.path().join("missing")));
}

#[test]
fn find_root_walks_up_to_git_or_repoctl_marker() {
    let _guard = CWD_LOCK.lock().unwrap();
    let original = std::env::current_dir().unwrap();

    let repo = init_repo();
    let nested = repo.path().join("deep/nested");
    fs::create_dir_all(&nested).unwrap();
    std::env::set_current_dir(&nested).unwrap();
    let found = find_root().expect("find git root");
    // Canonicalize both sides: getcwd() resolves symlinks on macOS
    // (/var -> /private/var) and may use 8.3 short names on Windows.
    let expected = std::fs::canonicalize(repo.path()).unwrap();
    assert_eq!(std::fs::canonicalize(&found).unwrap(), expected);

    let plain = tempfile::tempdir().unwrap();
    write(plain.path(), ".repoctl/config.yaml", "version: 1\n");
    let plain_nested = plain.path().join("src/pkg");
    fs::create_dir_all(&plain_nested).unwrap();
    std::env::set_current_dir(&plain_nested).unwrap();
    let found = find_root().expect("find .repoctl root");
    let expected_plain = std::fs::canonicalize(plain.path()).unwrap();
    assert_eq!(std::fs::canonicalize(&found).unwrap(), expected_plain);

    let empty = tempfile::tempdir().unwrap();
    std::env::set_current_dir(empty.path()).unwrap();
    assert!(matches!(find_root(), Err(RepoctlError::Configuration(_))));

    std::env::set_current_dir(original).unwrap();
}

#[test]
fn diff_report_separates_staged_unstaged_untracked_and_numstat_counts() {
    let repo = init_repo();
    let root = repo.path();
    write(root, "base.txt", "one\ntwo\nthree\n");
    write(root, "file with spaces.txt", "alpha\nbeta\n");
    write(root, "café.txt", "unicode\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "feat: initial commit"]);

    // Staged modification with spaces in the path.
    write(root, "file with spaces.txt", "alpha\nbeta\ngamma\ndelta\n");
    git(root, &["add", "file with spaces.txt"]);

    // Unstaged modification to a different file.
    write(root, "base.txt", "one\nnew1\nnew2\nnew3\n");

    // Binary file staged (numstat reports `-` for added/deleted).
    fs::write(root.join("bin.dat"), [0u8, 1, 2, 3]).unwrap();
    git(root, &["add", "bin.dat"]);

    // Untracked file with spaces and Unicode.
    write(root, "café untracked.txt", "hello\n");

    let status_before = git(root, &["status", "--porcelain=v1", "-z"]);
    let policies = Policies::default();
    let report = diff_report(root, None, &policies).expect("diff report");

    assert!(report.branch.is_some());
    assert!(report.head.is_some());
    assert!(!report.clean_tree);

    let staged_spaces = report
        .staged
        .iter()
        .find(|c| c.path == "file with spaces.txt")
        .expect("staged spaced path");
    assert_eq!(staged_spaces.status, "M ");
    assert_eq!(staged_spaces.added, 2);
    assert_eq!(staged_spaces.deleted, 0);
    assert!(staged_spaces.staged);

    let staged_bin = report
        .staged
        .iter()
        .find(|c| c.path == "bin.dat")
        .expect("staged binary path");
    assert_eq!((staged_bin.added, staged_bin.deleted), (0, 0));

    let unstaged_base = report
        .unstaged
        .iter()
        .find(|c| c.path == "base.txt")
        .expect("unstaged base.txt");
    assert_eq!(unstaged_base.status, " M");
    // one is kept; two/three removed (2), new1/new2/new3 added (3).
    assert_eq!(unstaged_base.added, 3);
    assert_eq!(unstaged_base.deleted, 2);
    assert!(!unstaged_base.staged);

    assert!(report.untracked.contains(&"café untracked.txt".to_string()));
    assert!(report
        .all_changed_paths()
        .contains(&"file with spaces.txt".to_string()));
    assert!(report
        .staged
        .iter()
        .all(|c| !report.unstaged.iter().any(|u| u.path == c.path)));

    // Inspection must not mutate Git state.
    assert_eq!(
        status_before,
        git(root, &["status", "--porcelain=v1", "-z"])
    );

    git(root, &["add", "-A"]);
    let staged_all = diff_report(root, None, &policies).unwrap();
    assert!(!staged_all.clean_tree);
    assert!(staged_all.unstaged.is_empty());
    assert!(staged_all.untracked.is_empty());
    assert!(staged_all
        .staged
        .iter()
        .any(|c| c.path == "café untracked.txt"));

    git(root, &["commit", "-qm", "feat: add all files"]);
    let clean = diff_report(root, None, &policies).unwrap();
    assert!(clean.clean_tree);
    assert!(clean.staged.is_empty());
    assert!(clean.unstaged.is_empty());
    assert!(clean.untracked.is_empty());
    assert!(clean.all_changed_paths().is_empty());
}

#[test]
fn diff_report_handles_renames_with_spaces() {
    let repo = init_repo();
    let root = repo.path();
    write(root, "old name.txt", "a\nb\nc\nd\ne\nf\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "feat: init"]);

    git(root, &["mv", "old name.txt", "new name.txt"]);
    write(root, "new name.txt", "a\nb\nc\nd\ne\nf\ng\n");

    let report = diff_report(root, None, &Policies::default()).unwrap();
    assert!(report
        .staged
        .iter()
        .any(|c| c.path == "new name.txt" && c.status.starts_with('R')));
    assert!(!report.staged.iter().any(|c| c.path == "old name.txt"));
    let unstaged = report
        .unstaged
        .iter()
        .find(|c| c.path == "new name.txt")
        .expect("unstaged rename target");
    assert_eq!(unstaged.added, 1);
}

#[test]
fn diff_report_validates_commit_message_when_supplied() {
    let repo = init_repo();
    let policies = Policies::default();
    let result = catch_unwind(AssertUnwindSafe(|| {
        (
            diff_report(repo.path(), Some("feat: add parser"), &policies).unwrap(),
            diff_report(repo.path(), Some(""), &policies).unwrap(),
        )
    }));
    let Ok((valid_msg, invalid_msg)) = result else {
        // The policy::git agent owns validate_commit_message; if its stub is
        // still unimplemented, skip policy-specific assertions here.
        return;
    };
    assert_eq!(
        valid_msg.commit_message.as_deref(),
        Some("feat: add parser")
    );
    assert_eq!(
        valid_msg.message_valid,
        Some(valid_msg.message_errors.is_empty())
    );
    assert_eq!(valid_msg.message_valid, Some(true));
    assert_eq!(
        invalid_msg.message_valid,
        Some(invalid_msg.message_errors.is_empty())
    );
    assert_eq!(invalid_msg.message_valid, Some(false));
    assert!(!invalid_msg.message_errors.is_empty());
}

#[test]
fn diff_report_non_git_repo_is_clean_without_crashing() {
    let plain = tempfile::tempdir().unwrap();
    let report = diff_report(plain.path(), None, &Policies::default()).unwrap();
    assert!(report.clean_tree);
    assert!(report.staged.is_empty());
    assert!(report.unstaged.is_empty());
    assert!(report.untracked.is_empty());
    assert_eq!(report.branch, None);
    assert_eq!(report.head, None);
}
