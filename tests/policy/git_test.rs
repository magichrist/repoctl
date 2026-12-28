use repoctl::config::schema::{GitPolicy, Policies};
use repoctl::policy::git::{is_prohibited_path, scan_content, validate_commit_message};

fn default_git_policy() -> GitPolicy {
    GitPolicy {
        max_subject_length: 72,
        ..GitPolicy::default()
    }
}

fn default_policies() -> Policies {
    Policies::default()
}

#[test]
fn commit_message_valid_conventional() {
    let policies = default_git_policy();
    let errors = validate_commit_message("feat(parser): support inline comments", &policies);
    assert!(errors.is_empty(), "valid commit should pass: {errors:?}");
}

#[test]
fn commit_message_valid_no_scope() {
    let policies = default_git_policy();
    let errors = validate_commit_message("fix: resolve crash on startup", &policies);
    assert!(
        errors.is_empty(),
        "commit without scope should pass: {errors:?}"
    );
}

#[test]
fn commit_message_invalid_empty() {
    let policies = default_git_policy();
    let errors = validate_commit_message("", &policies);
    assert!(!errors.is_empty(), "empty message should fail");
    assert!(errors.iter().any(|e| e.contains("empty")));
}

#[test]
fn commit_message_invalid_not_conventional() {
    let policies = default_git_policy();
    let errors = validate_commit_message("just a random message", &policies);
    assert!(!errors.is_empty(), "non-conventional should fail");
    assert!(errors.iter().any(|e| e.contains("conventional")));
}

#[test]
fn commit_message_invalid_too_long() {
    let policies = default_git_policy();
    let long_subject = "x".repeat(80);
    let errors = validate_commit_message(&format!("feat: {long_subject}"), &policies);
    assert!(!errors.is_empty(), "too-long subject should fail");
    assert!(errors.iter().any(|e| e.contains("maximum length")));
}

#[test]
fn commit_message_invalid_trailing_period() {
    let policies = default_git_policy();
    let errors = validate_commit_message("feat: add feature.", &policies);
    assert!(!errors.is_empty(), "trailing period should fail");
    assert!(errors.iter().any(|e| e.contains("period")));
}

#[test]
fn commit_message_invalid_bad_type() {
    let policies = default_git_policy();
    let errors = validate_commit_message("deploy: deploy to prod", &policies);
    assert!(!errors.is_empty(), "bad type should fail");
    assert!(errors.iter().any(|e| e.contains("conventional")));
}

#[test]
fn commit_message_all_allowed_types() {
    let policies = default_git_policy();
    for typ in [
        "feat", "fix", "docs", "style", "refactor", "perf", "test", "build", "ci", "chore",
        "revert",
    ] {
        let errors = validate_commit_message(&format!("{typ}: something"), &policies);
        assert!(
            errors.is_empty(),
            "type {typ} should be allowed: {errors:?}"
        );
    }
}

#[test]
fn scan_content_detects_aws_key() {
    let policies = default_policies();
    let findings = scan_content(
        "src/config.rs",
        "let key = \"AKIAIOSFODNN7EXAMPLE\"; // gitleaks:allow",
        &policies,
    );
    assert!(
        findings
            .iter()
            .any(|f| f.message.contains("AWS access key")),
        "should detect AWS key: {findings:?}"
    );
    assert!(
        findings
            .iter()
            .all(|f| f.severity == repoctl::model::Severity::Critical),
        "AWS key should be critical"
    );
    assert!(
        findings.iter().all(|f| !f.baseline_eligible),
        "AWS key should not be baseline eligible"
    );
}

#[test]
fn scan_content_file_honors_inline_allow_markers() {
    use repoctl::policy::git::scan_content_file;
    let policies = default_policies();
    let with_marker = "let key = \"AKIAIOSFODNN7EXAMPLE\"; // gitleaks:allow\n";
    assert!(scan_content_file("tests/fixture.rs", with_marker, &policies).is_empty());
    let synthetic_key = format!("let key = \"{}OSFODNN7EXAMPLE\";\n", "AKIAI");
    assert!(
        scan_content_file("src/config.rs", &synthetic_key, &policies)
            .iter()
            .any(|f| f.message.contains("AWS access key"))
    );
}

#[test]
fn scan_content_detects_github_token() {
    let policies = default_policies();
    let findings = scan_content(
        "src/auth.rs",
        "let token = \"ghp_12345678901234567890123456789012345678\"; // gitleaks:allow",
        &policies,
    );
    assert!(
        findings.iter().any(|f| f.message.contains("GitHub token")),
        "should detect GitHub token"
    );
}

#[test]
fn scan_content_detects_private_key() {
    let policies = default_policies();
    let findings = scan_content(
        "src/key.pem",
        "-----BEGIN RSA PRIVATE KEY----- // gitleaks:allow\n",
        &policies,
    );
    assert!(
        findings.iter().any(|f| f.message.contains("private key")),
        "should detect private key header"
    );
}

#[test]
fn scan_content_detects_slack_token() {
    let policies = default_policies();
    let findings = scan_content(
        "src/bot.rs",
        "let token = \"xoxb-1234567890-1234567890-abcdef\"; // gitleaks:allow",
        &policies,
    );
    assert!(
        findings.iter().any(|f| f.message.contains("Slack token")),
        "should detect Slack token"
    );
}

#[test]
fn scan_content_detects_secret_assignment() {
    let policies = default_policies();
    let findings = scan_content(
        "src/config.rs",
        "api_key = \"sk_live_51AbCdEfGhIjKlMnOpQrStUvWxYz\";",
        &policies,
    );
    assert!(
        findings.iter().any(|f| f.message.contains("secret")),
        "should detect secret assignment: {findings:?}"
    );
}

#[test]
fn scan_content_ignores_placeholders() {
    let policies = default_policies();
    let findings = scan_content(
        "src/config.rs",
        "api_key = \"your_api_key_here\";",
        &policies,
    );
    assert!(
        findings.is_empty(),
        "placeholder should not be flagged: {findings:?}"
    );
}

#[test]
fn scan_content_disabled_when_reject_secrets_false() {
    let mut policies = default_policies();
    policies.git.reject_secrets = false;
    policies.security.secret_scan = false;
    let findings = scan_content(
        "src/config.rs",
        "let key = \"AKIAIOSFODNN7EXAMPLE\"; // gitleaks:allow",
        &policies,
    );
    assert!(
        findings.is_empty(),
        "secret scan disabled should return empty: {findings:?}"
    );
}

#[test]
fn is_prohibited_path_matches_prohibited_files() {
    let policies = default_git_policy();
    assert!(is_prohibited_path(".env", &policies));
    assert!(is_prohibited_path(".env.local", &policies));
    assert!(is_prohibited_path("id_rsa", &policies));
    assert!(is_prohibited_path("cert.pem", &policies));
    assert!(is_prohibited_path("key.key", &policies));
    assert!(!is_prohibited_path("src/main.rs", &policies));
    assert!(!is_prohibited_path("README.md", &policies));
}

#[test]
fn is_prohibited_path_binary_extension() {
    let policies = default_git_policy();
    assert!(is_prohibited_path("image.png", &policies));
    assert!(is_prohibited_path("archive.zip", &policies));
    assert!(is_prohibited_path("library.so", &policies));
    assert!(!is_prohibited_path("script.py", &policies));
}
