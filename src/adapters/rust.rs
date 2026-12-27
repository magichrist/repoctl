//! Rust language adapter plus optional cross-language security scanners.

use crate::config::schema::Config;
use crate::model::{Language, Package, Project, Requirement, Task, TaskKind, Tool};

const LANG: Language = Language::Rust;

struct Capability {
    tool: Tool,
    kind: TaskKind,
    id: String,
    label: String,
    cwd: String,
    unavailable_reason: Option<String>,
}

pub fn tools(project: &Project, config: &Config) -> Vec<Tool> {
    build(project, config).into_iter().map(|c| c.tool).collect()
}

pub fn tasks(project: &Project, config: &Config) -> Vec<Task> {
    build(project, config).into_iter().map(into_task).collect()
}

fn into_task(cap: Capability) -> Task {
    if let Some(reason) = cap.unavailable_reason {
        let mut task = Task::skipped(cap.id, cap.kind, cap.label, cap.tool.language, reason);
        task.cwd = Some(cap.cwd);
        task.requirement = Requirement::Unavailable;
        task.tool = Some(cap.tool);
        task
    } else {
        let command = std::iter::once(cap.tool.command.clone())
            .chain(cap.tool.args.clone())
            .collect();
        Task::new(
            cap.id,
            cap.kind,
            cap.label,
            command,
            Some(cap.cwd),
            cap.tool.requirement,
            cap.tool.language,
            Some(cap.tool),
        )
    }
}

fn packages_for(project: &Project) -> Vec<Package> {
    project
        .packages
        .iter()
        .filter(|p| p.language == LANG)
        .cloned()
        .collect()
}

fn posix(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_string()
}

fn package_cwd(pkg: &Package) -> String {
    let root = posix(&pkg.root).trim_end_matches('/').to_string();
    if root.is_empty() || root == "." {
        ".".to_string()
    } else {
        root
    }
}

fn select(config: &Config, key: &str, default: &str) -> String {
    config
        .tools
        .for_language(LANG)
        .get(key)
        .unwrap_or(default)
        .trim()
        .to_string()
}

#[allow(clippy::too_many_arguments)]
fn tool(
    name: impl Into<String>,
    command: impl Into<String>,
    args: Vec<String>,
    requirement: Requirement,
    language: Option<Language>,
    purpose: impl Into<String>,
    install_hint: impl Into<String>,
) -> Tool {
    Tool {
        name: name.into(),
        command: command.into(),
        args,
        version_args: None,
        requirement,
        language,
        purpose: purpose.into(),
        install_hint: install_hint.into(),
    }
}

fn make_cap(
    cwd: &str,
    id_prefix: &str,
    suffix: &str,
    kind: TaskKind,
    label: impl Into<String>,
    selected: Tool,
) -> Capability {
    Capability {
        tool: selected,
        kind,
        id: format!("{id_prefix}:{cwd}:{suffix}"),
        label: label.into(),
        cwd: cwd.to_string(),
        unavailable_reason: None,
    }
}

fn unavailable(
    cap: &mut Capability,
    reason: impl Into<String>,
    supported: &[&str],
    configured: &str,
) {
    cap.tool.requirement = Requirement::Unavailable;
    cap.tool.args.clear();
    cap.unavailable_reason = Some(format!(
        "{} (supported: {}; received '{configured}')",
        reason.into(),
        supported.join(", ")
    ));
}

fn build(project: &Project, config: &Config) -> Vec<Capability> {
    let mut caps = Vec::new();

    for pkg in packages_for(project) {
        let cwd = package_cwd(&pkg);
        let label_suffix = if cwd == "." {
            String::new()
        } else {
            format!(" ({cwd})")
        };

        // Formatter check (non-mutating).
        let formatter = select(config, "formatter", "rustfmt");
        let mut cap = make_cap(
            &cwd,
            "rust",
            "format-check",
            TaskKind::FormatCheck,
            format!("Rust format check{label_suffix}"),
            match formatter.as_str() {
                "rustfmt" | "cargo-fmt" | "cargo" => tool(
                    "cargo-fmt",
                    "cargo",
                    vec!["fmt".to_string(), "--check".to_string()],
                    Requirement::Required,
                    Some(LANG),
                    "Check Rust formatting with cargo fmt --check",
                    "Install rustfmt via rustup (`rustup component add rustfmt`).",
                ),
                other => tool(
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    Some(LANG),
                    "Unknown configured Rust formatter",
                    "Configure tools.rust.formatter as 'rustfmt' or 'cargo-fmt'.",
                ),
            },
        );
        if !matches!(formatter.as_str(), "rustfmt" | "cargo-fmt" | "cargo") {
            unavailable(
                &mut cap,
                format!("Unknown configured Rust formatter '{formatter}'"),
                &["rustfmt", "cargo-fmt", "cargo"],
                &formatter,
            );
        }
        caps.push(cap);

        // Clippy lint.
        let linter = select(config, "linter", "clippy");
        let mut cap = make_cap(
            &cwd,
            "rust",
            "lint",
            TaskKind::Lint,
            format!("Rust lint{label_suffix}"),
            match linter.as_str() {
                "clippy" | "cargo-clippy" | "cargo" => tool(
                    "cargo-clippy",
                    "cargo",
                    vec![
                        "clippy".to_string(),
                        "--all-targets".to_string(),
                        "--all-features".to_string(),
                        "--".to_string(),
                        "-D".to_string(),
                        "warnings".to_string(),
                    ],
                    Requirement::Required,
                    Some(LANG),
                    "Lint Rust with Clippy",
                    "Install clippy via rustup (`rustup component add clippy`).",
                ),
                other => tool(
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    Some(LANG),
                    "Unknown configured Rust linter",
                    "Configure tools.rust.linter as 'clippy' or 'cargo-clippy'.",
                ),
            },
        );
        if !matches!(linter.as_str(), "clippy" | "cargo-clippy" | "cargo") {
            unavailable(
                &mut cap,
                format!("Unknown configured Rust linter '{linter}'"),
                &["clippy", "cargo-clippy", "cargo"],
                &linter,
            );
        }
        caps.push(cap);

        // Type/borrow check.
        let typechecker = select(config, "typechecker", "cargo-check");
        let mut cap = make_cap(
            &cwd,
            "rust",
            "typecheck",
            TaskKind::Typecheck,
            format!("Rust typecheck{label_suffix}"),
            match typechecker.as_str() {
                "cargo-check" | "cargo" | "check" => tool(
                    "cargo-check",
                    "cargo",
                    vec!["check".to_string(), "--all-targets".to_string()],
                    Requirement::Required,
                    Some(LANG),
                    "Type-check all Rust targets",
                    "Install Rust via rustup (https://rustup.rs).",
                ),
                other => tool(
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    Some(LANG),
                    "Unknown configured Rust type checker",
                    "Configure tools.rust.typechecker as 'cargo-check'.",
                ),
            },
        );
        if !matches!(typechecker.as_str(), "cargo-check" | "cargo" | "check") {
            unavailable(
                &mut cap,
                format!("Unknown configured Rust type checker '{typechecker}'"),
                &["cargo-check", "cargo"],
                &typechecker,
            );
        }
        caps.push(cap);

        // Tests: always run `cargo test`, even for libraries without tests.
        let tester = select(config, "tester", "cargo");
        let mut cap = make_cap(
            &cwd,
            "rust",
            "test",
            TaskKind::UnitTests,
            format!("Rust tests{label_suffix}"),
            match tester.as_str() {
                "cargo" | "cargo-test" => tool(
                    "cargo-test",
                    "cargo",
                    vec!["test".to_string(), "--all-targets".to_string()],
                    Requirement::Required,
                    Some(LANG),
                    "Run all Rust tests with cargo test",
                    "Install Rust via rustup (https://rustup.rs).",
                ),
                "nextest" => tool(
                    "cargo-nextest",
                    "cargo",
                    vec![
                        "nextest".to_string(),
                        "run".to_string(),
                        "--all-targets".to_string(),
                    ],
                    Requirement::Required,
                    Some(LANG),
                    "Run Rust tests with cargo-nextest",
                    "Install cargo-nextest (`cargo install cargo-nextest`).",
                ),
                other => tool(
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    Some(LANG),
                    "Unknown configured Rust test runner",
                    "Configure tools.rust.tester as 'cargo' or 'nextest'.",
                ),
            },
        );
        if !matches!(tester.as_str(), "cargo" | "cargo-test" | "nextest") {
            unavailable(
                &mut cap,
                format!("Unknown configured Rust test runner '{tester}'"),
                &["cargo", "cargo-test", "nextest"],
                &tester,
            );
        }
        caps.push(cap);

        // Build.
        let builder = select(config, "builder", "cargo");
        let mut cap = make_cap(
            &cwd,
            "rust",
            "build",
            TaskKind::Build,
            format!("Rust build{label_suffix}"),
            match builder.as_str() {
                "cargo" | "cargo-build" => tool(
                    "cargo-build",
                    "cargo",
                    vec!["build".to_string()],
                    Requirement::Required,
                    Some(LANG),
                    "Build Rust package with cargo build",
                    "Install Rust via rustup (https://rustup.rs).",
                ),
                other => tool(
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    Some(LANG),
                    "Unknown configured Rust builder",
                    "Configure tools.rust.builder as 'cargo'.",
                ),
            },
        );
        if !matches!(builder.as_str(), "cargo" | "cargo-build") {
            unavailable(
                &mut cap,
                format!("Unknown configured Rust builder '{builder}'"),
                &["cargo", "cargo-build"],
                &builder,
            );
        }
        caps.push(cap);

        // Optional dependency audit.
        let audit = select(config, "dependency_audit", "cargo-audit");
        let mut cap = make_cap(
            &cwd,
            "rust",
            "dependency-audit",
            TaskKind::DependencyAudit,
            format!("Rust dependency audit{label_suffix}"),
            match audit.as_str() {
                // Invoke the cargo-audit/cargo-deny binaries directly so tool
                // resolution fails cleanly (optional skip) when the subcommand
                // is not installed, instead of `cargo` erroring at runtime.
                "cargo-audit" | "cargo" => tool(
                    "cargo-audit",
                    "cargo-audit",
                    vec!["audit".to_string()],
                    Requirement::Optional,
                    Some(LANG),
                    "Audit Rust dependencies with cargo-audit",
                    "Install cargo-audit (`cargo install cargo-audit`).",
                ),
                "cargo-deny" => tool(
                    "cargo-deny",
                    "cargo-deny",
                    vec!["deny".to_string(), "check".to_string(), "advisories".to_string()],
                    Requirement::Optional,
                    Some(LANG),
                    "Audit Rust dependencies with cargo-deny",
                    "Install cargo-deny (`cargo install cargo-deny`).",
                ),
                "none" | "off" | "disabled" => tool(
                    "dependency-audit-disabled",
                    "",
                    Vec::new(),
                    Requirement::Unavailable,
                    Some(LANG),
                    "Rust dependency audit disabled by configuration",
                    "Remove tools.rust.dependency_audit=none to enable the optional audit.",
                ),
                other => tool(
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    Some(LANG),
                    "Unknown configured Rust dependency auditor",
                    "Configure tools.rust.dependency_audit as 'cargo-audit', 'cargo-deny', or 'none'.",
                ),
            },
        );
        match audit.as_str() {
            "cargo-audit" | "cargo" | "cargo-deny" => {}
            "none" | "off" | "disabled" => {
                cap.unavailable_reason =
                    Some("Rust dependency audit disabled by configuration".to_string());
            }
            other => unavailable(
                &mut cap,
                format!("Unknown configured Rust dependency auditor '{audit}'"),
                &["cargo-audit", "cargo-deny", "none"],
                other,
            ),
        }
        caps.push(cap);

        // Optional Rust-specific security scanner override.
        if let Some(security) = config.tools.for_language(LANG).get("security") {
            let security = security.trim();
            let (name, command, args, hint) = match security {
                "gitleaks" => (
                    "gitleaks",
                    "gitleaks",
                    vec![
                        "detect".to_string(),
                        "--no-banner".to_string(),
                        "--redact".to_string(),
                    ],
                    "Install gitleaks (https://github.com/gitleaks/gitleaks).",
                ),
                "semgrep" => (
                    "semgrep",
                    "semgrep",
                    vec![
                        "scan".to_string(),
                        "--error".to_string(),
                        "--quiet".to_string(),
                    ],
                    "Install semgrep (e.g. `pip install semgrep`).",
                ),
                "none" | "off" | "disabled" => (
                    "security-disabled",
                    "",
                    Vec::new(),
                    "Remove tools.rust.security=none to enable optional scanning.",
                ),
                other => (
                    other,
                    other,
                    Vec::new(),
                    "Configure tools.rust.security as 'gitleaks', 'semgrep', or 'none'.",
                ),
            };
            let requirement = match security {
                "gitleaks" | "semgrep" => Requirement::Optional,
                _ => Requirement::Unavailable,
            };
            let mut cap = make_cap(
                &cwd,
                "rust",
                "security-audit",
                TaskKind::SecurityAudit,
                format!("Rust security audit{label_suffix}"),
                tool(
                    name,
                    command,
                    args,
                    requirement,
                    Some(LANG),
                    "Optional Rust security scan",
                    hint,
                ),
            );
            match security {
                "gitleaks" | "semgrep" => {}
                "none" | "off" | "disabled" => {
                    cap.unavailable_reason =
                        Some("Rust security scan disabled by configuration".to_string());
                }
                other => unavailable(
                    &mut cap,
                    format!("Unknown configured Rust security scanner '{other}'"),
                    &["gitleaks", "semgrep", "none"],
                    other,
                ),
            }
            caps.push(cap);
        }
    }

    // Cross-language optional security tools, emitted once at the project root.
    caps.push(make_cap(
        ".",
        "security",
        "secret-scan",
        TaskKind::SecretScan,
        "Secret scan (Gitleaks)",
        tool(
            "gitleaks",
            "gitleaks",
            vec![
                "detect".to_string(),
                "--no-banner".to_string(),
                "--redact".to_string(),
            ],
            Requirement::Optional,
            None,
            "Scan repository for leaked secrets with Gitleaks",
            "Install gitleaks (https://github.com/gitleaks/gitleaks).",
        ),
    ));
    caps.push(make_cap(
        ".",
        "security",
        "static-analysis",
        TaskKind::StaticAnalysis,
        "Static analysis (Semgrep)",
        tool(
            "semgrep",
            "semgrep",
            vec![
                "scan".to_string(),
                "--error".to_string(),
                "--quiet".to_string(),
            ],
            Requirement::Optional,
            None,
            "Run Semgrep static analysis across the repository",
            "Install semgrep (e.g. `pip install semgrep`).",
        ),
    ));

    caps
}

/// Create tasks for Rust detected only via source files (no package manifest).
/// Note: Rust tools (`cargo fmt`, `cargo clippy`, `cargo check`, `cargo test`)
/// require a `Cargo.toml`; without one they will fail gracefully as missing
/// tool or tool failure rather than producing false positives.
pub(crate) fn source_tasks(
    _project: &Project,
    config: &Config,
    _source_roots: &[String],
) -> Vec<Task> {
    let mut tasks = Vec::new();
    let cwd = ".".to_string();
    let label_suffix = String::new();

    // Formatter check (non-mutating).
    let formatter = select(config, "formatter", "rustfmt");
    let mut cap = make_cap(
        &cwd,
        "rust",
        "format-check",
        TaskKind::FormatCheck,
        format!("Rust format check{label_suffix}"),
        match formatter.as_str() {
            "rustfmt" | "cargo-fmt" | "cargo" => tool(
                "cargo-fmt",
                "cargo",
                vec!["fmt".to_string(), "--check".to_string()],
                Requirement::Required,
                Some(LANG),
                "Check Rust formatting with cargo fmt --check",
                "Install rustfmt via rustup (`rustup component add rustfmt`).",
            ),
            other => tool(
                other,
                other,
                Vec::new(),
                Requirement::Unavailable,
                Some(LANG),
                "Unknown configured Rust formatter",
                "Configure tools.rust.formatter as 'rustfmt' or 'cargo-fmt'.",
            ),
        },
    );
    if !matches!(formatter.as_str(), "rustfmt" | "cargo-fmt" | "cargo") {
        unavailable(
            &mut cap,
            format!("Unknown configured Rust formatter '{formatter}'"),
            &["rustfmt", "cargo-fmt", "cargo"],
            &formatter,
        );
    }
    tasks.push(into_task(cap));

    // Clippy lint.
    let linter = select(config, "linter", "clippy");
    let mut cap = make_cap(
        &cwd,
        "rust",
        "lint",
        TaskKind::Lint,
        format!("Rust lint{label_suffix}"),
        match linter.as_str() {
            "clippy" | "cargo-clippy" | "cargo" => tool(
                "cargo-clippy",
                "cargo",
                vec![
                    "clippy".to_string(),
                    "--all-targets".to_string(),
                    "--all-features".to_string(),
                    "--".to_string(),
                    "-D".to_string(),
                    "warnings".to_string(),
                ],
                Requirement::Required,
                Some(LANG),
                "Lint Rust with Clippy",
                "Install clippy via rustup (`rustup component add clippy`).",
            ),
            other => tool(
                other,
                other,
                Vec::new(),
                Requirement::Unavailable,
                Some(LANG),
                "Unknown configured Rust linter",
                "Configure tools.rust.linter as 'clippy' or 'cargo-clippy'.",
            ),
        },
    );
    if !matches!(linter.as_str(), "clippy" | "cargo-clippy" | "cargo") {
        unavailable(
            &mut cap,
            format!("Unknown configured Rust linter '{linter}'"),
            &["clippy", "cargo-clippy", "cargo"],
            &linter,
        );
    }
    tasks.push(into_task(cap));

    // Type/borrow check.
    let typechecker = select(config, "typechecker", "cargo-check");
    let mut cap = make_cap(
        &cwd,
        "rust",
        "typecheck",
        TaskKind::Typecheck,
        format!("Rust typecheck{label_suffix}"),
        match typechecker.as_str() {
            "cargo-check" | "cargo" | "check" => tool(
                "cargo-check",
                "cargo",
                vec!["check".to_string(), "--all-targets".to_string()],
                Requirement::Required,
                Some(LANG),
                "Type-check all Rust targets",
                "Install Rust via rustup (https://rustup.rs).",
            ),
            other => tool(
                other,
                other,
                Vec::new(),
                Requirement::Unavailable,
                Some(LANG),
                "Unknown configured Rust type checker",
                "Configure tools.rust.typechecker as 'cargo-check'.",
            ),
        },
    );
    if !matches!(typechecker.as_str(), "cargo-check" | "cargo" | "check") {
        unavailable(
            &mut cap,
            format!("Unknown configured Rust type checker '{typechecker}'"),
            &["cargo-check", "cargo"],
            &typechecker,
        );
    }
    tasks.push(into_task(cap));

    // Tests.
    let tester = select(config, "tester", "cargo");
    let mut cap = make_cap(
        &cwd,
        "rust",
        "test",
        TaskKind::UnitTests,
        format!("Rust tests{label_suffix}"),
        match tester.as_str() {
            "cargo" | "cargo-test" => tool(
                "cargo-test",
                "cargo",
                vec!["test".to_string(), "--all-targets".to_string()],
                Requirement::Required,
                Some(LANG),
                "Run all Rust tests with cargo test",
                "Install Rust via rustup (https://rustup.rs).",
            ),
            "nextest" => tool(
                "cargo-nextest",
                "cargo",
                vec![
                    "nextest".to_string(),
                    "run".to_string(),
                    "--all-targets".to_string(),
                ],
                Requirement::Required,
                Some(LANG),
                "Run Rust tests with cargo-nextest",
                "Install cargo-nextest (`cargo install cargo-nextest`).",
            ),
            other => tool(
                other,
                other,
                Vec::new(),
                Requirement::Unavailable,
                Some(LANG),
                "Unknown configured Rust test runner",
                "Configure tools.rust.tester as 'cargo' or 'nextest'.",
            ),
        },
    );
    if !matches!(tester.as_str(), "cargo" | "cargo-test" | "nextest") {
        unavailable(
            &mut cap,
            format!("Unknown configured Rust test runner '{tester}'"),
            &["cargo", "cargo-test", "nextest"],
            &tester,
        );
    }
    tasks.push(into_task(cap));

    // Build.
    let builder = select(config, "builder", "cargo");
    let mut cap = make_cap(
        &cwd,
        "rust",
        "build",
        TaskKind::Build,
        format!("Rust build{label_suffix}"),
        match builder.as_str() {
            "cargo" | "cargo-build" => tool(
                "cargo-build",
                "cargo",
                vec!["build".to_string()],
                Requirement::Required,
                Some(LANG),
                "Build Rust package with cargo build",
                "Install Rust via rustup (https://rustup.rs).",
            ),
            other => tool(
                other,
                other,
                Vec::new(),
                Requirement::Unavailable,
                Some(LANG),
                "Unknown configured Rust builder",
                "Configure tools.rust.builder as 'cargo'.",
            ),
        },
    );
    if !matches!(builder.as_str(), "cargo" | "cargo-build") {
        unavailable(
            &mut cap,
            format!("Unknown configured Rust builder '{builder}'"),
            &["cargo", "cargo-build"],
            &builder,
        );
    }
    tasks.push(into_task(cap));

    tasks
}
