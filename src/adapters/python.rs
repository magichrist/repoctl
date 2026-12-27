//! Python language adapter: tool descriptors and non-mutating task definitions.

use std::path::Path;

use crate::config::schema::Config;
use crate::model::{Language, Package, Project, Requirement, Task, TaskKind, Tool};

const LANG: Language = Language::Python;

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
        let mut task = Task::skipped(cap.id, cap.kind, cap.label, Some(LANG), reason);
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
            Some(LANG),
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

/// Resolve roots declared on a package into paths relative to the package cwd.
fn relative_roots(pkg: &Package, roots: &[String], default_dot: bool) -> Vec<String> {
    let cwd = package_cwd(pkg);
    let prefix = if cwd == "." {
        String::new()
    } else {
        format!("{cwd}/")
    };
    let mut out = Vec::new();
    for raw in roots {
        let norm = posix(raw).trim_end_matches('/').to_string();
        if norm.is_empty() || norm == "." || Path::new(&norm).is_absolute() {
            continue;
        }
        let rel = if !prefix.is_empty() && norm.starts_with(&prefix) {
            norm[prefix.len()..].to_string()
        } else {
            norm
        };
        if rel.is_empty() || rel == "." || out.contains(&rel) {
            continue;
        }
        out.push(rel);
    }
    if out.is_empty() && default_dot {
        out.push(".".to_string());
    }
    out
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
    purpose: impl Into<String>,
    install_hint: impl Into<String>,
) -> Tool {
    Tool {
        name: name.into(),
        command: command.into(),
        args,
        version_args: None,
        requirement,
        language: Some(LANG),
        purpose: purpose.into(),
        install_hint: install_hint.into(),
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

fn make_cap(
    package: &Package,
    suffix: &str,
    kind: TaskKind,
    label: impl Into<String>,
    selected: Tool,
) -> Capability {
    let cwd = package_cwd(package);
    Capability {
        tool: selected,
        kind,
        id: format!("{}:{}:{suffix}", LANG.as_str(), cwd),
        label: label.into(),
        cwd,
        unavailable_reason: None,
    }
}

fn build(project: &Project, config: &Config) -> Vec<Capability> {
    let mut caps = Vec::new();
    for pkg in packages_for(project) {
        let source_roots = relative_roots(&pkg, &pkg.source_roots, true);
        let test_roots = relative_roots(&pkg, &pkg.test_roots, false);
        let label_prefix = if pkg.root == "." {
            String::new()
        } else {
            format!(" ({})", pkg.root)
        };

        // Formatter (non-mutating check).
        let formatter = select(config, "formatter", "ruff");
        let mut cap = make_cap(
            &pkg,
            "format-check",
            TaskKind::FormatCheck,
            format!("Python format check{label_prefix}"),
            match formatter.as_str() {
                "ruff" => tool(
                    "ruff",
                    "ruff",
                    ["format", "--check"]
                        .into_iter()
                        .chain(source_roots.iter().map(String::as_str))
                        .map(str::to_string)
                        .collect(),
                    Requirement::Required,
                    "Check Python formatting with Ruff",
                    "Install ruff (e.g. `pip install ruff` or `uv tool install ruff`).",
                ),
                "black" => tool(
                    "black",
                    "black",
                    ["--check"]
                        .into_iter()
                        .chain(source_roots.iter().map(String::as_str))
                        .map(str::to_string)
                        .collect(),
                    Requirement::Required,
                    "Check Python formatting with Black",
                    "Install black (e.g. `pip install black`).",
                ),
                other => tool(
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    "Unknown configured Python formatter",
                    "Configure tools.python.formatter as 'ruff' or 'black'.",
                ),
            },
        );
        if !matches!(formatter.as_str(), "ruff" | "black") {
            unavailable(
                &mut cap,
                format!("Unknown configured Python formatter '{formatter}'"),
                &["ruff", "black"],
                &formatter,
            );
        }
        caps.push(cap);

        // Linter.
        let linter = select(config, "linter", "ruff");
        let mut cap = make_cap(
            &pkg,
            "lint",
            TaskKind::Lint,
            format!("Python lint{label_prefix}"),
            match linter.as_str() {
                "ruff" => tool(
                    "ruff",
                    "ruff",
                    ["check"]
                        .into_iter()
                        .chain(source_roots.iter().map(String::as_str))
                        .map(str::to_string)
                        .collect(),
                    Requirement::Required,
                    "Lint Python with Ruff",
                    "Install ruff (e.g. `pip install ruff` or `uv tool install ruff`).",
                ),
                "flake8" => tool(
                    "flake8",
                    "flake8",
                    source_roots.clone(),
                    Requirement::Required,
                    "Lint Python with Flake8",
                    "Install flake8 (e.g. `pip install flake8`).",
                ),
                "pylint" => tool(
                    "pylint",
                    "pylint",
                    source_roots.clone(),
                    Requirement::Required,
                    "Lint Python with Pylint",
                    "Install pylint (e.g. `pip install pylint`).",
                ),
                other => tool(
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    "Unknown configured Python linter",
                    "Configure tools.python.linter as 'ruff', 'flake8', or 'pylint'.",
                ),
            },
        );
        if !matches!(linter.as_str(), "ruff" | "flake8" | "pylint") {
            unavailable(
                &mut cap,
                format!("Unknown configured Python linter '{linter}'"),
                &["ruff", "flake8", "pylint"],
                &linter,
            );
        }
        caps.push(cap);

        // Type checker.
        let typechecker = select(config, "typechecker", "pyright");
        let mut cap = make_cap(
            &pkg,
            "typecheck",
            TaskKind::Typecheck,
            format!("Python type check{label_prefix}"),
            match typechecker.as_str() {
                "pyright" => tool(
                    "pyright",
                    "pyright",
                    source_roots.clone(),
                    Requirement::Required,
                    "Type-check Python with Pyright",
                    "Install pyright (e.g. `npm install -g pyright` or `pip install pyright`).",
                ),
                "mypy" => tool(
                    "mypy",
                    "mypy",
                    source_roots.clone(),
                    Requirement::Required,
                    "Type-check Python with mypy",
                    "Install mypy (e.g. `pip install mypy`).",
                ),
                other => tool(
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    "Unknown configured Python type checker",
                    "Configure tools.python.typechecker as 'pyright' or 'mypy'.",
                ),
            },
        );
        if !matches!(typechecker.as_str(), "pyright" | "mypy") {
            unavailable(
                &mut cap,
                format!("Unknown configured Python type checker '{typechecker}'"),
                &["pyright", "mypy"],
                &typechecker,
            );
        }
        caps.push(cap);

        // Test runner.
        let tester = select(config, "tester", "pytest");
        let resolved_tester = if tester == "auto" {
            if which::which("pytest").is_ok() {
                "pytest".to_string()
            } else {
                "unittest".to_string()
            }
        } else {
            tester.clone()
        };
        let mut cap = make_cap(
            &pkg,
            "test",
            TaskKind::UnitTests,
            format!("Python tests{label_prefix}"),
            match resolved_tester.as_str() {
                "pytest" => tool(
                    "pytest",
                    "pytest",
                    test_roots.clone(),
                    Requirement::Required,
                    "Run Python tests with pytest",
                    "Install pytest (e.g. `pip install pytest`).",
                ),
                "unittest" => {
                    let mut args = vec![
                        "-m".to_string(),
                        "unittest".to_string(),
                        "discover".to_string(),
                    ];
                    let suite = test_roots
                        .first()
                        .cloned()
                        .unwrap_or_else(|| ".".to_string());
                    args.extend(["-s".to_string(), suite]);
                    tool(
                        "unittest",
                        "python3",
                        args,
                        Requirement::Required,
                        "Run Python tests with unittest discovery",
                        "Install Python 3 and ensure `python3` is on PATH.",
                    )
                }
                other => tool(
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    "Unknown configured Python test runner",
                    "Configure tools.python.tester as 'pytest', 'unittest', or 'auto'.",
                ),
            },
        );
        if !matches!(resolved_tester.as_str(), "pytest" | "unittest") {
            unavailable(
                &mut cap,
                format!("Unknown configured Python test runner '{tester}'"),
                &["pytest", "unittest", "auto"],
                &tester,
            );
        }
        caps.push(cap);

        // Optional security scanner.
        let security = select(config, "security", "bandit");
        let mut cap = make_cap(
            &pkg,
            "security-audit",
            TaskKind::SecurityAudit,
            format!("Python security audit{label_prefix}"),
            match security.as_str() {
                "bandit" => tool(
                    "bandit",
                    "bandit",
                    ["-r"]
                        .into_iter()
                        .chain(source_roots.iter().map(String::as_str))
                        .map(str::to_string)
                        .collect(),
                    Requirement::Optional,
                    "Scan Python sources with Bandit",
                    "Install bandit (e.g. `pip install bandit`).",
                ),
                "semgrep" => tool(
                    "semgrep",
                    "semgrep",
                    ["scan", "--error", "--quiet"]
                        .into_iter()
                        .chain(source_roots.iter().map(String::as_str))
                        .map(str::to_string)
                        .collect(),
                    Requirement::Optional,
                    "Scan Python sources with Semgrep",
                    "Install semgrep (e.g. `pip install semgrep`).",
                ),
                "none" | "off" | "disabled" => tool(
                    "security-disabled",
                    "",
                    Vec::new(),
                    Requirement::Unavailable,
                    "Python security audit disabled by configuration",
                    "Remove tools.python.security=none to enable the optional audit.",
                ),
                other => tool(
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    "Unknown configured Python security scanner",
                    "Configure tools.python.security as 'bandit', 'semgrep', or 'none'.",
                ),
            },
        );
        match security.as_str() {
            "bandit" | "semgrep" => {}
            "none" | "off" | "disabled" => {
                cap.unavailable_reason =
                    Some("Python security audit disabled by configuration".to_string());
            }
            _ => unavailable(
                &mut cap,
                format!("Unknown configured Python security scanner '{security}'"),
                &["bandit", "semgrep", "none"],
                &security,
            ),
        }
        caps.push(cap);

        // Optional dependency audit.
        let audit = select(config, "dependency_audit", "pip-audit");
        let mut cap = make_cap(
            &pkg,
            "dependency-audit",
            TaskKind::DependencyAudit,
            format!("Python dependency audit{label_prefix}"),
            match audit.as_str() {
                "pip-audit" => tool(
                    "pip-audit",
                    "pip-audit",
                    Vec::new(),
                    Requirement::Optional,
                    "Audit Python dependencies with pip-audit",
                    "Install pip-audit (e.g. `pip install pip-audit`).",
                ),
                "none" | "off" | "disabled" => tool(
                    "dependency-audit-disabled",
                    "",
                    Vec::new(),
                    Requirement::Unavailable,
                    "Python dependency audit disabled by configuration",
                    "Remove tools.python.dependency_audit=none to enable the optional audit.",
                ),
                other => tool(
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    "Unknown configured Python dependency auditor",
                    "Configure tools.python.dependency_audit as 'pip-audit' or 'none'.",
                ),
            },
        );
        match audit.as_str() {
            "pip-audit" => {}
            "none" | "off" | "disabled" => {
                cap.unavailable_reason =
                    Some("Python dependency audit disabled by configuration".to_string());
            }
            _ => unavailable(
                &mut cap,
                format!("Unknown configured Python dependency auditor '{audit}'"),
                &["pip-audit", "none"],
                &audit,
            ),
        }
        caps.push(cap);
    }
    caps
}

/// Create tasks for Python detected only via source files (no package
/// manifest). Uses default tools from config and the given source roots.
pub fn source_tasks(
    project: &Project,
    config: &Config,
    source_roots: &[String],
) -> Vec<Task> {
    let mut tasks = Vec::new();
    let cwd = ".".to_string();
    let label_prefix = String::new();

    // Formatter (non-mutating check).
    let formatter = select(config, "formatter", "ruff");
    let mut cap = make_cap(
        &Package {
            root: cwd.clone(),
            name: project.name.clone(),
            language: LANG,
            manifest: String::new(),
            lockfile: None,
            package_manager: None,
            toolchain: None,
            source_roots: source_roots.to_vec(),
            test_roots: Vec::new(),
            dependencies: Vec::new(),
            workspace: None,
        },
        "format-check",
        TaskKind::FormatCheck,
        format!("Python format check{label_prefix}"),
        match formatter.as_str() {
            "ruff" => tool(
                "ruff",
                "ruff",
                ["format", "--check"]
                    .into_iter()
                    .chain(source_roots.iter().map(String::as_str))
                    .map(str::to_string)
                    .collect(),
                Requirement::Required,
                "Check Python formatting with Ruff",
                "Install ruff (e.g. `pip install ruff` or `uv tool install ruff`).",
            ),
            "black" => tool(
                "black",
                "black",
                ["--check"]
                    .into_iter()
                    .chain(source_roots.iter().map(String::as_str))
                    .map(str::to_string)
                    .collect(),
                Requirement::Required,
                "Check Python formatting with Black",
                "Install black (e.g. `pip install black`).",
            ),
            other => tool(
                other,
                other,
                Vec::new(),
                Requirement::Unavailable,
                "Unknown configured Python formatter",
                "Configure tools.python.formatter as 'ruff' or 'black'.",
            ),
        },
    );
    if !matches!(formatter.as_str(), "ruff" | "black") {
        cap.unavailable_reason = Some(format!(
            "Unknown configured Python formatter '{formatter}'"
        ));
    }
    tasks.push(into_task(cap));

    // Linter.
    let linter = select(config, "linter", "ruff");
    let mut cap = make_cap(
        &Package {
            root: cwd.clone(),
            name: project.name.clone(),
            language: LANG,
            manifest: String::new(),
            lockfile: None,
            package_manager: None,
            toolchain: None,
            source_roots: source_roots.to_vec(),
            test_roots: Vec::new(),
            dependencies: Vec::new(),
            workspace: None,
        },
        "lint",
        TaskKind::Lint,
        format!("Python lint{label_prefix}"),
        match linter.as_str() {
            "ruff" => tool(
                "ruff",
                "ruff",
                ["check"]
                    .into_iter()
                    .chain(source_roots.iter().map(String::as_str))
                    .map(str::to_string)
                    .collect(),
                Requirement::Required,
                "Lint Python with Ruff",
                "Install ruff (e.g. `pip install ruff` or `uv tool install ruff`).",
            ),
            "flake8" => tool(
                "flake8",
                "flake8",
                source_roots.to_vec(),
                Requirement::Required,
                "Lint Python with Flake8",
                "Install flake8 (e.g. `pip install flake8`).",
            ),
            "pylint" => tool(
                "pylint",
                "pylint",
                source_roots.to_vec(),
                Requirement::Required,
                "Lint Python with Pylint",
                "Install pylint (e.g. `pip install pylint`).",
            ),
            other => tool(
                other,
                other,
                Vec::new(),
                Requirement::Unavailable,
                "Unknown configured Python linter",
                "Configure tools.python.linter as 'ruff', 'flake8', or 'pylint'.",
            ),
        },
    );
    if !matches!(linter.as_str(), "ruff" | "flake8" | "pylint") {
        cap.unavailable_reason = Some(format!(
            "Unknown configured Python linter '{linter}'"
        ));
    }
    tasks.push(into_task(cap));

    // Type checker.
    let typechecker = select(config, "typechecker", "pyright");
    let mut cap = make_cap(
        &Package {
            root: cwd.clone(),
            name: project.name.clone(),
            language: LANG,
            manifest: String::new(),
            lockfile: None,
            package_manager: None,
            toolchain: None,
            source_roots: source_roots.to_vec(),
            test_roots: Vec::new(),
            dependencies: Vec::new(),
            workspace: None,
        },
        "typecheck",
        TaskKind::Typecheck,
        format!("Python type check{label_prefix}"),
        match typechecker.as_str() {
            "pyright" => tool(
                "pyright",
                "pyright",
                source_roots.to_vec(),
                Requirement::Required,
                "Type-check Python with Pyright",
                "Install pyright (e.g. `npm install -g pyright` or `pip install pyright`).",
            ),
            "mypy" => tool(
                "mypy",
                "mypy",
                source_roots.to_vec(),
                Requirement::Required,
                "Type-check Python with mypy",
                "Install mypy (e.g. `pip install mypy`).",
            ),
            other => tool(
                other,
                other,
                Vec::new(),
                Requirement::Unavailable,
                "Unknown configured Python type checker",
                "Configure tools.python.typechecker as 'pyright' or 'mypy'.",
            ),
        },
    );
    if !matches!(typechecker.as_str(), "pyright" | "mypy") {
        cap.unavailable_reason = Some(format!(
            "Unknown configured Python type checker '{typechecker}'"
        ));
    }
    tasks.push(into_task(cap));

    // Test runner.
    let tester = select(config, "tester", "pytest");
    let resolved_tester = if tester == "auto" {
        if which::which("pytest").is_ok() {
            "pytest".to_string()
        } else {
            "unittest".to_string()
        }
    } else {
        tester.clone()
    };
    let mut cap = make_cap(
        &Package {
            root: cwd.clone(),
            name: project.name.clone(),
            language: LANG,
            manifest: String::new(),
            lockfile: None,
            package_manager: None,
            toolchain: None,
            source_roots: source_roots.to_vec(),
            test_roots: Vec::new(),
            dependencies: Vec::new(),
            workspace: None,
        },
        "test",
        TaskKind::UnitTests,
        format!("Python tests{label_prefix}"),
        match resolved_tester.as_str() {
            "pytest" => tool(
                "pytest",
                "pytest",
                Vec::new(),
                Requirement::Required,
                "Run Python tests with pytest",
                "Install pytest (e.g. `pip install pytest`).",
            ),
            "unittest" => tool(
                "unittest",
                "python3",
                vec![
                    "-m".to_string(),
                    "unittest".to_string(),
                    "discover".to_string(),
                ],
                Requirement::Required,
                "Run Python tests with unittest discovery",
                "Install Python 3 and ensure `python3` is on PATH.",
            ),
            other => tool(
                other,
                other,
                Vec::new(),
                Requirement::Unavailable,
                "Unknown configured Python test runner",
                "Configure tools.python.tester as 'pytest', 'unittest', or 'auto'.",
            ),
        },
    );
    if !matches!(resolved_tester.as_str(), "pytest" | "unittest") {
        cap.unavailable_reason = Some(format!(
            "Unknown configured Python test runner '{tester}'"
        ));
    }
    tasks.push(into_task(cap));

    tasks
}
