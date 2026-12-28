//! Command-line interface (clap derive).

use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

use crate::model::OutputFormat;

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum FormatArg {
    Human,
    Json,
    Sarif,
}

impl From<FormatArg> for OutputFormat {
    fn from(value: FormatArg) -> Self {
        match value {
            FormatArg::Human => Self::Human,
            FormatArg::Json => Self::Json,
            FormatArg::Sarif => Self::Sarif,
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "repoctl",
    version,
    about = "Local-first repository engineering CLI for Python, JavaScript, TypeScript, and Rust",
    long_about = "Detects project structure and orchestrates existing tools, policies, quality ratchets, agent workflows, Git gates, and release checks."
)]
pub struct Cli {
    /// Output format.
    #[arg(long, global = true, value_enum, default_value_t = FormatArg::Human)]
    pub format: FormatArg,

    /// Hide skipped checks ([SKIP]) from human output.
    #[arg(long, short, global = true)]
    pub quiet: bool,

    /// Include verbose diagnostics and command output.
    #[arg(long, short, global = true)]
    pub verbose: bool,

    /// Disable ANSI colors.
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Operate on the repository at this path instead of discovering one.
    #[arg(long, global = true)]
    pub root: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Initialize committed `docs/` policy/config and starter `AGENTS.md`.
    Init(InitArgs),
    /// Detect languages, manifests, workspaces, and toolchains.
    Detect,
    /// Summarize project structure and active policy.
    Inspect,
    /// Check Repoctl and required tools.
    Doctor,
    /// Run tests; support `--changed` and `--all`.
    Test(TestArgs),
    /// Non-mutating format check, lint, type check, and config validation.
    Check,
    /// Build detected targets.
    Build,
    /// Full configured verification (authoritative gate).
    Verify,
    /// Validate pending Git changes before commit (never creates a commit).
    CommitGate(CommitGateArgs),
    /// Hygiene and quality ratchet.
    Kaizen(KaizenArgs),
    /// Print concise agent context; `--validate`, `--report`.
    Agent(AgentArgs),
    /// Check release readiness (never publishes or pushes).
    Release(ReleaseArgs),
}

#[derive(Debug, clap::Args)]
pub struct InitArgs {
    /// Overwrite existing generated `docs/`, `.github/`, and `AGENTS.md` files.
    #[arg(long)]
    pub force: bool,
    /// GitHub owner/handle written to CODEOWNERS and docs/ownership.yaml.
    #[arg(long)]
    pub owner: Option<String>,
    /// Seed the baseline with current findings so fresh projects do not fail the ratchet.
    #[arg(long)]
    pub seed_baseline: bool,
}

#[derive(Debug, clap::Args)]
pub struct TestArgs {
    /// Run only tests affected by pending Git changes (falls back to full suite).
    #[arg(long, conflicts_with = "all")]
    pub changed: bool,
    /// Force full test suites.
    #[arg(long)]
    pub all: bool,
}

#[derive(Debug, clap::Args)]
pub struct CommitGateArgs {
    /// Validate the supplied commit message (or read from stdin with `-`).
    #[arg(long, short)]
    pub message: Option<String>,
    /// Allow new Kaizen findings in this change (still reports them).
    #[arg(long)]
    pub allow_new_violations: bool,
}

#[derive(Debug, clap::Args)]
pub struct KaizenArgs {
    /// Explicitly rebuild `.repoctl/baseline.json` from current findings.
    #[arg(long, conflicts_with = "strict")]
    pub refresh: bool,
    /// Reject all findings, ignoring existing baseline entries.
    #[arg(long)]
    pub strict: bool,
    /// Restrict analysis to paths changed in Git.
    #[arg(long)]
    pub changed: bool,
}

#[derive(Debug, clap::Args)]
pub struct AgentArgs {
    /// Validate repository gates and policy/baseline protections.
    #[arg(long)]
    pub validate: bool,
    /// Emit a machine-readable validation report.
    #[arg(long)]
    pub report: bool,
}

#[derive(Debug, clap::Args)]
pub struct ReleaseArgs {
    /// Skip full verification (not recommended; main/release should stay full).
    #[arg(long)]
    pub skip_verify: bool,
}

/// Run the parsed CLI and return a stable process exit code.
pub fn run(cli: Cli) -> i32 {
    let format: OutputFormat = cli.format.into();
    crate::commands::dispatch(cli, format)
}
