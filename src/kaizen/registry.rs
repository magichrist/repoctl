//! Canonical registry of repository-specific Kaizen rules.
//!
//! Rules describe repository hygiene rather than generic language linting.
//! Every finding produced by the policy engine carries a stable ID declared here
//! (or a dynamic `KZN-INV-<ID>` derived from `docs/invariants.md`).

use std::path::Path;

use crate::config::schema::{Config, Policies};
use crate::error::Severity;
use crate::model::{Finding, Language, Project, RuleCategory};

#[derive(Debug, Clone, Copy)]
pub struct Rule {
    pub id: &'static str,
    pub category: RuleCategory,
    pub severity: Severity,
    pub explanation: &'static str,
    pub detection: &'static str,
    pub remediation: &'static str,
    pub languages: &'static [Language],
    pub baseline_eligible: bool,
    pub critical: bool,
}

const ALL_LANGUAGES: &[Language] = &[
    Language::Python,
    Language::JavaScript,
    Language::TypeScript,
    Language::Rust,
];
const NO_LANGUAGES: &[Language] = &[];

/// All registered rules, sorted by rule ID.
pub fn rules() -> Vec<Rule> {
    let mut all = vec![
        // Structure
        Rule {
            id: "KZN-STR-001",
            category: RuleCategory::Structure,
            severity: Severity::Medium,
            explanation: "Accidental OS/editor artifacts pollute the repository and obscure real changes.",
            detection: "Match known accidental filenames and extensions (.DS_Store, Thumbs.db, desktop.ini, *.swp, *.orig, *.rej, *.log, *.tmp).",
            remediation: "Delete the artifact and add a matching pattern to .gitignore.",
            languages: NO_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        Rule {
            id: "KZN-STR-002",
            category: RuleCategory::Structure,
            severity: Severity::Medium,
            explanation: "Source modules at the repository root bypass conventional source layout.",
            detection: "Detect language source files directly at the root outside known build/config entrypoints.",
            remediation: "Move the module into a conventional source root such as src/, lib/, app/, or python/.",
            languages: ALL_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        Rule {
            id: "KZN-STR-003",
            category: RuleCategory::Structure,
            severity: Severity::Low,
            explanation: "Oversized directories make navigation, review, and incremental checks slow.",
            detection: "Count non-generated, non-vendored files per directory and warn above the configured limit.",
            remediation: "Split the directory into smaller, cohesive subdirectories or modules.",
            languages: NO_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        Rule {
            id: "KZN-STR-004",
            category: RuleCategory::Structure,
            severity: Severity::Medium,
            explanation: "Generated artifacts committed inside source trees drift from their generator and confuse reviewers.",
            detection: "Look for generated-file markers and generated naming patterns under source roots when classify_generated is enabled.",
            remediation: "Move generated output out of source trees, ignore it, and regenerate it during the build.",
            languages: ALL_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        // Source
        Rule {
            id: "KZN-SRC-001",
            category: RuleCategory::Source,
            severity: Severity::Medium,
            explanation: "Very large source files accumulate unrelated responsibilities and hamper review.",
            detection: "Compare line counts of application source files with policies.complexity.max_file_lines.",
            remediation: "Split the file along module or feature boundaries; avoid mechanical line-count padding.",
            languages: ALL_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        Rule {
            id: "KZN-SRC-002",
            category: RuleCategory::Source,
            severity: Severity::Medium,
            explanation: "Long functions are harder to test and reason about; treat this as a maintenance signal.",
            detection: "Parse Python, JS/TS, and Rust function boundaries and compare span with max_function_lines.",
            remediation: "Extract cohesive helpers with clear names and focused unit tests.",
            languages: ALL_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        Rule {
            id: "KZN-SRC-003",
            category: RuleCategory::Source,
            severity: Severity::High,
            explanation: "High branch density correlates with defects and untested execution paths.",
            detection: "Count branch keywords and operators per function and compare with max_cyclomatic.",
            remediation: "Simplify control flow, guard clauses, or split independent branches into smaller functions.",
            languages: ALL_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        // Architecture
        Rule {
            id: "KZN-ARCH-001",
            category: RuleCategory::Architecture,
            severity: Severity::High,
            explanation: "Forbidden imports violate declared dependency direction between modules.",
            detection: "Extract import statements from source files and match policies.architecture.forbidden_imports.",
            remediation: "Remove the forbidden dependency or introduce an approved interface/abstraction.",
            languages: ALL_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        Rule {
            id: "KZN-ARCH-002",
            category: RuleCategory::Architecture,
            severity: Severity::High,
            explanation: "Circular module dependencies make components impossible to build, test, and reuse independently.",
            detection: "Build a directed module graph from internal imports and detect cycles with DFS.",
            remediation: "Break the cycle by extracting shared types/interfaces into an independent module.",
            languages: ALL_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        Rule {
            id: "KZN-ARCH-003",
            category: RuleCategory::Architecture,
            severity: Severity::Medium,
            explanation: "Source files outside declared ownership roots have no accountable owner or boundary.",
            detection: "Compare source file paths against declared path roots in the ownership file.",
            remediation: "Move the file under an owned root or add an explicit ownership entry with a named owner.",
            languages: ALL_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        // Documentation
        Rule {
            id: "KZN-DOC-001",
            category: RuleCategory::Documentation,
            severity: Severity::Low,
            explanation: "Public APIs without documentation are hard to use correctly.",
            detection: "Check exported/public declarations for adjacent documentation comments when check_public_api is enabled.",
            remediation: "Document public signatures, contracts, and error behavior.",
            languages: ALL_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        Rule {
            id: "KZN-DOC-002",
            category: RuleCategory::Documentation,
            severity: Severity::Medium,
            explanation: "Configuration and schema drift silently invalidates documented behavior.",
            detection: "Compare documented config keys and workflow tasks against the versioned schemas.",
            remediation: "Update documentation and schema together in the same change.",
            languages: NO_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        // Git
        Rule {
            id: "KZN-GIT-001",
            category: RuleCategory::Git,
            severity: Severity::Critical,
            explanation: "Credential material and private keys must never be committed to version control.",
            detection: "Match policies.git.prohibited_files globs and private key extensions.",
            remediation: "Remove the file from the repository, revoke exposed credentials, and add the pattern to .gitignore.",
            languages: NO_LANGUAGES,
            baseline_eligible: false,
            critical: true,
        },
        Rule {
            id: "KZN-GIT-002",
            category: RuleCategory::Git,
            severity: Severity::Medium,
            explanation: "Binary files accidentally committed into source trees bloat history and break diffs.",
            detection: "Detect binary file extensions outside designated asset directories.",
            remediation: "Move the binary to an assets directory or Git LFS and remove it from the source tree.",
            languages: NO_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        Rule {
            id: "KZN-GIT-003",
            category: RuleCategory::Git,
            severity: Severity::High,
            explanation: "Conventional commit messages keep history searchable and automation reliable.",
            detection: "Validate type(scope): subject, allowed types, subject length, and trailing punctuation.",
            remediation: "Use a conventional commit header such as 'feat(parser): support inline comments'.",
            languages: NO_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        // Security
        Rule {
            id: "KZN-SEC-001",
            category: RuleCategory::Security,
            severity: Severity::Critical,
            explanation: "Hardcoded secrets in tracked content expose credentials to anyone with repository access.",
            detection: "Scan content for AWS keys, GitHub/Slack tokens, private key headers, and high-entropy secret assignments.",
            remediation: "Rotate the exposed credential immediately, remove it from the file and history, and load it from a secret store.",
            languages: NO_LANGUAGES,
            baseline_eligible: false,
            critical: true,
        },
        Rule {
            id: "KZN-SEC-002",
            category: RuleCategory::Security,
            severity: Severity::High,
            explanation: "Insecure API usage introduces exploitable behavior in managed repositories.",
            detection: "Correlate security policy checks and dependency/static-analysis findings with repository-specific rules.",
            remediation: "Replace the unsafe construct with a safe equivalent and add a regression test.",
            languages: ALL_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
        // Invariants (dynamic rule IDs use KZN-INV-<ID> from docs/invariants.md)
        Rule {
            id: "KZN-INV-000",
            category: RuleCategory::Invariants,
            severity: Severity::High,
            explanation: "Repository-specific executable invariant declared in docs/invariants.md.",
            detection: "Parse executable invariant lines and evaluate forbid/must-not-contain/require assertions.",
            remediation: "Fix the offending code or artifact so the declared invariant holds.",
            languages: NO_LANGUAGES,
            baseline_eligible: true,
            critical: false,
        },
    ];
    all.sort_by_key(|r| r.id);
    all
}

/// Look up a rule by ID. Dynamic `KZN-INV-<ID>` rules inherit the invariant template metadata.
pub fn rule(id: &str) -> Option<Rule> {
    rules().into_iter().find(|r| r.id == id).or_else(|| {
        let rest = id.strip_prefix("KZN-INV-")?;
        if !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            rule("KZN-INV-000")
        } else {
            None
        }
    })
}

/// Collect all policy findings for a project, with rule metadata and scoped exceptions applied.
pub fn findings_for_project(
    root: &Path,
    project: &Project,
    config: &Config,
    policies: &Policies,
    changed: Option<&[String]>,
) -> Vec<Finding> {
    crate::kaizen::ratchet::collect_findings(root, project, config, policies, changed)
}
