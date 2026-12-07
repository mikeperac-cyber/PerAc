use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use perac_core::audit::{self, AuditSeverity};
use perac_core::budget::{self, BudgetItem, Collision, ProfileBudget};
use perac_core::checks::{self, Severity};
use perac_core::doctor::{self, DoctorOptions};
use perac_core::evals::{self, EvalRunOptions, EvalVerdict};
use perac_core::evolve::{self, GapMineOptions, ProposeOptions};
use perac_core::guide::{self, ActionPriority, GuideOptions};
use perac_core::harness::{HarnessKind, McpServerSpec};
use perac_core::history;
use perac_core::hooks::{self, HookFormat};
use perac_core::import::{self, ImportOptions};
use perac_core::mcp;
use perac_core::pack::{self, PackExportOptions};
use perac_core::project::{self, ProjectManifest};
use perac_core::provider::{self, ProviderKind};
use perac_core::prune::{self, PruneVerdict};
use perac_core::report::{self, ReportFormat};
use perac_core::route;
use perac_core::scaffold::{self, ScaffoldOptions};
use perac_core::starter;
use perac_core::sync::{self, SyncMode, SyncOptions};
use perac_core::text;
use perac_core::usage::{self, UsageOptions, UsageSource};
use perac_core::{AssetType, PeracError, Status, Workspace};
use serde::Serialize;

#[derive(Parser)]
#[command(
    name = "perac",
    version,
    about = "Control plane and harness manager for personal agent tooling"
)]
struct Cli {
    /// Workspace directory (defaults to $PERAC_WORKSPACE or ~/.perac)
    #[arg(long, global = true, value_name = "PATH")]
    workspace: Option<PathBuf>,

    /// Emit pure JSON output to stdout
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Bootstrap a workspace, optionally enable git pre-commit hook, sync harnesses, and verify
    Init(InitArgs),
    /// Link or render active skills, agents, and profiles into harnesses (dry-run by default)
    Sync(SyncArgs),
    /// Audit link health, MCP registration, and git hook across harnesses
    Doctor(DoctorArgs),
    /// Validate workspace rules, INDEX.md parity, eval coverage, secrets, and machine paths
    Check(CheckArgs),
    /// Measure standing context token cost per asset and profile, and detect overlaps
    Budget(BudgetArgs),
    /// Validate and run prompt-to-asset routing evals (offline lexical or LLM provider)
    Route(RouteArgs),
    /// List, validate, run (via LLM provider), or override eval tasks and results
    Eval(EvalArgs),
    /// Scan harness JSONL transcripts for recorded skill and agent invocations
    Usage(UsageArgs),
    /// Score assets keep/narrow/deprecate from usage, evals, and profiles (dry-run by default)
    Prune(PruneArgs),
    /// Diagnose workspace health score or recommend skills/agents and workflow for a task
    Guide(GuideArgs),
    /// Propose, apply, mine, inspect history, or roll back self-evolutions
    Evolve(EvolveArgs),
    /// Scaffold a check-clean skill, agent, or plugin bundle and update INDEX.md
    New(NewArgs),
    /// Serve the embedded read-only stdio MCP server (9 tools)
    Mcp,
    /// Run static zero-LLM security audit across workspace or target path
    Audit(AuditArgs),
    /// Quarantine, audit, and import external skills, agents, MCP servers, or packs
    Import(ImportArgs),
    /// Export, inspect, or install portable .perac-pack.json bundles
    Pack(PackArgs),
    /// Detect repository stack, initialize perac.toml, and sync project-local harnesses
    Project(ProjectArgs),
    /// Execute fast runtime guardrail and telemetry hooks (reads JSON payload from stdin)
    Hook(HookArgs),
    /// Inspect and install PerAc runtime hooks in supported harness settings
    Hooks(HooksArgs),
    /// View or record workspace health, security, and routing trend history
    History(HistoryArgs),
    /// Generate portable SVG badge, Markdown summary, or JSON workspace report
    Report(ReportArgs),
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum TargetArg {
    All,
    Claude,
    Codex,
    Cursor,
    Gemini,
    #[value(name = "opencode")]
    OpenCode,
    Windsurf,
    Cline,
    Copilot,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum SourceArg {
    All,
    Claude,
    Codex,
    Cursor,
    Gemini,
    #[value(name = "opencode")]
    OpenCode,
    Windsurf,
    Cline,
    Copilot,
}

impl From<SourceArg> for UsageSource {
    fn from(value: SourceArg) -> Self {
        match value {
            SourceArg::All => UsageSource::All,
            SourceArg::Claude => UsageSource::Claude,
            SourceArg::Codex => UsageSource::Codex,
            SourceArg::Cursor => UsageSource::Cursor,
            SourceArg::Gemini => UsageSource::Gemini,
            SourceArg::OpenCode => UsageSource::OpenCode,
            SourceArg::Windsurf => UsageSource::Windsurf,
            SourceArg::Cline => UsageSource::Cline,
            SourceArg::Copilot => UsageSource::Copilot,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum VerdictArg {
    Keep,
    Narrow,
    Remove,
}

impl From<VerdictArg> for EvalVerdict {
    fn from(value: VerdictArg) -> Self {
        match value {
            VerdictArg::Keep => EvalVerdict::Keep,
            VerdictArg::Narrow => EvalVerdict::Narrow,
            VerdictArg::Remove => EvalVerdict::Remove,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Default)]
enum ProviderArg {
    #[default]
    Ollama,
    #[value(name = "openai-compat", alias = "openai", alias = "lmstudio")]
    OpenAiCompat,
}

impl From<ProviderArg> for ProviderKind {
    fn from(value: ProviderArg) -> Self {
        match value {
            ProviderArg::Ollama => ProviderKind::Ollama,
            ProviderArg::OpenAiCompat => ProviderKind::OpenAiCompat,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum NewAssetTypeArg {
    Skill,
    Agent,
    Plugin,
}

impl From<NewAssetTypeArg> for AssetType {
    fn from(value: NewAssetTypeArg) -> Self {
        match value {
            NewAssetTypeArg::Skill => AssetType::Skill,
            NewAssetTypeArg::Agent => AssetType::Agent,
            NewAssetTypeArg::Plugin => AssetType::Plugin,
        }
    }
}

#[derive(Args)]
struct InitArgs {
    /// Materialize the embedded starter skills, agent, profiles, and evals
    #[arg(long)]
    starter: bool,

    /// Target harness(es) to sync
    #[arg(long = "target", value_enum, value_delimiter = ',')]
    targets: Vec<TargetArg>,

    /// Profile name to sync instead of the whole workspace
    #[arg(long)]
    profile: Option<String>,

    /// Plugin bundle name to sync instead of the whole workspace
    #[arg(long)]
    plugin: Option<String>,

    /// Override destination directory (requires a single --target)
    #[arg(long)]
    dest: Option<PathBuf>,

    /// Apply changes to git hooks and harness targets (dry-run otherwise)
    #[arg(long)]
    apply: bool,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Default)]
enum SyncModeArg {
    #[default]
    Full,
    Lazy,
}

impl From<SyncModeArg> for SyncMode {
    fn from(value: SyncModeArg) -> Self {
        match value {
            SyncModeArg::Full => SyncMode::Full,
            SyncModeArg::Lazy => SyncMode::Lazy,
        }
    }
}

#[derive(Args)]
struct SyncArgs {
    /// Target harness(es) to sync
    #[arg(long = "target", value_enum, value_delimiter = ',')]
    targets: Vec<TargetArg>,

    /// Profile name to sync instead of the whole workspace
    #[arg(long)]
    profile: Option<String>,

    /// Plugin bundle name to sync instead of the whole workspace
    #[arg(long)]
    plugin: Option<String>,

    /// Override destination directory (requires a single --target)
    #[arg(long)]
    dest: Option<PathBuf>,

    /// Sync all selected skills (`full`) or only the on-demand `perac-router` stub (`lazy`)
    #[arg(long, value_enum, default_value_t = SyncModeArg::Full)]
    mode: SyncModeArg,

    /// Apply filesystem changes to harness targets (dry-run otherwise)
    #[arg(long)]
    apply: bool,

    /// Replace existing copies or foreign links after creating timestamped backups
    #[arg(long)]
    force: bool,
}

#[derive(Args)]
struct DoctorArgs {
    /// Target harness(es) to audit
    #[arg(long = "target", value_enum, value_delimiter = ',')]
    targets: Vec<TargetArg>,

    /// Override destination directory (requires a single --target)
    #[arg(long)]
    dest: Option<PathBuf>,

    /// Plan or execute mechanical repairs (dangling links, identical copies, drifted generated rules)
    #[arg(long)]
    fix: bool,

    /// Apply repairs with timestamped backups (dry-run otherwise)
    #[arg(long)]
    apply: bool,
}

#[derive(Args)]
struct CheckArgs {
    /// Print nothing on pass (errors still print to stderr)
    #[arg(long)]
    quiet: bool,
}

#[derive(Args)]
struct BudgetArgs {
    /// Measure a single profile instead of the whole workspace
    #[arg(long)]
    profile: Option<String>,

    /// Fail with exit code 1 if carried tokens exceed this limit
    #[arg(long)]
    max: Option<i64>,

    /// Jaccard similarity threshold (0..=1) for collision reporting
    #[arg(long, default_value_t = 0.5)]
    threshold: f64,
}

#[derive(Args)]
struct RouteArgs {
    /// Validate evals/routes/*.md cases without executing routing
    #[arg(long)]
    check: bool,

    /// Route via LLM using this model instead of the offline lexical router
    #[arg(long)]
    model: Option<String>,

    /// LLM provider backend when --model is set
    #[arg(long, value_enum, default_value_t = ProviderArg::Ollama)]
    provider: ProviderArg,

    /// Provider base URL (Ollama or OpenAI-compatible API endpoint)
    #[arg(long)]
    api_url: Option<String>,

    /// Ollama base URL (defaults to OLLAMA_HOST or http://127.0.0.1:11434)
    #[arg(long)]
    ollama_url: Option<String>,

    /// Minimum required accuracy (0..=1); exits 1 if below
    #[arg(long)]
    min: Option<f64>,

    /// Request timeout in seconds for model calls
    #[arg(long, default_value_t = 300)]
    timeout: u64,
}

#[derive(Args)]
struct EvalArgs {
    #[command(subcommand)]
    command: Option<EvalSubcommand>,
}

#[derive(Subcommand)]
enum EvalSubcommand {
    /// List eval tasks in evals/tasks/
    List,
    /// Validate eval tasks and result files
    Check,
    /// Run baseline vs. with-asset prompt and grade with LLM-as-judge
    Run {
        /// Eval task name (stem of evals/tasks/<task>.md)
        task: String,
        /// Model used for baseline and with-asset runs
        #[arg(long)]
        model: String,
        /// Judge model (defaults to --model)
        #[arg(long)]
        judge: Option<String>,
        /// LLM provider backend
        #[arg(long, value_enum, default_value_t = ProviderArg::Ollama)]
        provider: ProviderArg,
        /// Provider base URL (Ollama or OpenAI-compatible API endpoint)
        #[arg(long)]
        api_url: Option<String>,
        /// Ollama base URL (defaults to OLLAMA_HOST or http://127.0.0.1:11434)
        #[arg(long)]
        ollama_url: Option<String>,
        /// Request timeout in seconds per generation call
        #[arg(long, default_value_t = 300)]
        timeout: u64,
    },
    /// Record a human verdict override on an existing eval result file
    Override {
        /// Result file path (e.g. evals/results/task-2026-12-07.md)
        result: String,
        /// Override verdict
        #[arg(long, value_enum)]
        verdict: VerdictArg,
        /// Optional rationale recorded alongside the override
        #[arg(long)]
        note: Option<String>,
    },
}

#[derive(Args)]
struct UsageArgs {
    /// Only count invocations within the last N days (0 = all time)
    #[arg(long, default_value_t = 0)]
    days: u64,

    /// Transcript source to scan
    #[arg(long, value_enum, default_value_t = SourceArg::All)]
    source: SourceArg,

    /// List catalogued skills and agents with no recorded use
    #[arg(long)]
    unused: bool,

    /// Treat uses older than this duration (e.g. 90d, 12w, 6m, 1y) as unused
    #[arg(long, default_value = "0")]
    stale: String,

    /// List assets marked deprecated in INDEX.md alongside recorded hits
    #[arg(long)]
    deprecated: bool,

    /// Exit 1 when any active asset has no recorded use
    #[arg(long)]
    strict: bool,
}

#[derive(Args)]
struct PruneArgs {
    /// Treat uses older than this duration (e.g. 90d, 12w, 6m, 1y) as stale
    #[arg(long, default_value = "0")]
    stale: String,

    /// Only scan transcripts from the last N days (0 = all time)
    #[arg(long, default_value_t = 0)]
    days: u64,

    /// Transcript source to scan
    #[arg(long, value_enum, default_value_t = SourceArg::All)]
    source: SourceArg,

    /// Mark deprecate verdicts as deprecated in INDEX.md (dry-run otherwise)
    #[arg(long)]
    apply: bool,
}

#[derive(Args)]
struct GuideArgs {
    /// Recommend matching assets and a multi-step workflow for a task prompt
    #[arg(long)]
    task: Option<String>,

    /// Maximum number of asset recommendations to return when --task is set
    #[arg(long, default_value_t = 5)]
    limit: usize,

    /// Standing context token budget limit for workspace health diagnosis
    #[arg(long)]
    budget_limit: Option<usize>,

    /// Scan local harness transcripts for Utilization scoring
    #[arg(long)]
    usage: bool,

    /// Record a deduplicated health snapshot to .perac-history/snapshots.jsonl
    #[arg(long)]
    record: bool,
}

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
struct EvolveArgs {
    #[command(flatten)]
    propose: EvolveProposeArgs,

    #[command(subcommand)]
    command: Option<EvolveSubcommand>,
}

#[derive(Args, Clone)]
struct EvolveProposeArgs {
    /// Optional LLM model to assist description rewrites and eval task generation
    #[arg(long)]
    model: Option<String>,

    /// LLM provider backend when --model is set
    #[arg(long, value_enum, default_value_t = ProviderArg::Ollama)]
    provider: ProviderArg,

    /// Provider base URL (Ollama or OpenAI-compatible API endpoint)
    #[arg(long)]
    api_url: Option<String>,

    /// Ollama base URL (defaults to OLLAMA_HOST or http://127.0.0.1:11434)
    #[arg(long)]
    ollama_url: Option<String>,

    /// Jaccard similarity threshold (0..=1) for collision detection
    #[arg(long, default_value_t = 0.5)]
    threshold: f64,

    /// Maximum number of proposals to generate
    #[arg(long, default_value_t = 10)]
    max: usize,

    /// Request timeout in seconds for model calls
    #[arg(long, default_value_t = 120)]
    timeout: u64,
}

#[derive(Subcommand)]
enum EvolveSubcommand {
    /// Propose verified description rewrites, eval tasks, and routing cases
    Propose(EvolveProposeArgs),
    /// Apply proposed evolutions with pre-mutation snapshots (dry-run by default)
    Apply {
        #[command(flatten)]
        propose: EvolveProposeArgs,
        /// Specific proposal ID(s) to apply (applies all proposed items if omitted)
        #[arg(long = "id", value_delimiter = ',')]
        ids: Vec<String>,
        /// Write evolution changes and snapshot record to disk (dry-run otherwise)
        #[arg(long)]
        apply: bool,
    },
    /// Scan harness transcripts for recurring uncovered user prompts
    Mine {
        /// Only scan transcript lines within the last N days (0 = all time)
        #[arg(long, default_value_t = 90)]
        days: u64,
        /// Minimum prompt cluster occurrences to report
        #[arg(long, default_value_t = 3)]
        min_count: usize,
        /// Maximum number of skill gaps to report
        #[arg(long, default_value_t = 10)]
        max: usize,
        /// Transcript source to scan
        #[arg(long, value_enum, default_value_t = SourceArg::All)]
        source: SourceArg,
    },
    /// List applied and rolled-back evolution records newest-first
    History,
    /// Restore files from an applied evolution snapshot (dry-run by default)
    Rollback {
        /// Evolution record ID (from `perac evolve history`)
        id: String,
        /// Restore pre-evolution files on disk (dry-run otherwise)
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Args)]
struct NewArgs {
    /// Asset type to scaffold
    #[arg(value_enum)]
    asset_type: NewAssetTypeArg,

    /// Asset name (lowercase kebab-case: ^[a-z0-9][a-z0-9-]*$)
    name: String,

    /// Triggering description (must start with "Use when" for skills and agents)
    #[arg(long)]
    description: String,

    /// Target harnesses recorded in INDEX.md and plugin manifests
    #[arg(long = "harnesses", value_delimiter = ',')]
    harnesses: Vec<String>,

    /// Also create an initial eval task and routing regression case
    #[arg(long)]
    with_eval: bool,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum AuditSeverityArg {
    Critical,
    High,
    Medium,
    Low,
}

impl From<AuditSeverityArg> for AuditSeverity {
    fn from(value: AuditSeverityArg) -> Self {
        match value {
            AuditSeverityArg::Critical => AuditSeverity::Critical,
            AuditSeverityArg::High => AuditSeverity::High,
            AuditSeverityArg::Medium => AuditSeverity::Medium,
            AuditSeverityArg::Low => AuditSeverity::Low,
        }
    }
}

#[derive(Args)]
struct AuditArgs {
    /// Audit an arbitrary file or directory instead of the workspace
    #[arg(long, value_name = "PATH")]
    path: Option<PathBuf>,

    /// Minimum required trust score (0..=100); exits 1 if below
    #[arg(long, value_parser = clap::value_parser!(u8).range(0..=100))]
    min_score: Option<u8>,

    /// Exit 1 when any non-waived finding reaches or exceeds this severity
    #[arg(long, value_enum)]
    fail_on: Option<AuditSeverityArg>,
}

#[derive(Args)]
struct ImportArgs {
    /// Local directory, file, .perac-pack.json bundle, Git URL, or github:<owner>/<repo>
    source: String,

    /// Override imported asset name (kebab-case)
    #[arg(long)]
    name: Option<String>,

    /// Relative subdirectory inside a directory or Git repository
    #[arg(long)]
    subpath: Option<String>,

    /// Git branch, tag, or commit ref when importing from Git
    #[arg(long = "ref")]
    git_ref: Option<String>,

    /// Install normalized assets into the workspace and update INDEX.md (dry-run otherwise)
    #[arg(long)]
    apply: bool,

    /// Allow installing even when non-waived Critical security findings exist
    #[arg(long)]
    allow_risky: bool,
}

#[derive(Args)]
struct PackArgs {
    #[command(subcommand)]
    command: PackSubcommand,
}

#[derive(Subcommand)]
enum PackSubcommand {
    /// Export non-deprecated workspace assets into a SHA-256-verified .perac-pack.json bundle
    Export {
        /// Profile name to export instead of the whole workspace
        #[arg(long)]
        profile: Option<String>,
        /// Plugin bundle name to export instead of the whole workspace
        #[arg(long)]
        plugin: Option<String>,
        /// Override pack name in manifest metadata
        #[arg(long)]
        name: Option<String>,
        /// Override pack description in manifest metadata
        #[arg(long)]
        description: Option<String>,
        /// Allow export even when secret/machine-path or Critical audit findings exist
        #[arg(long)]
        allow_risky: bool,
        /// Write pretty JSON pack to FILE (prints to stdout if omitted)
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
    /// Verify integrity and inspect contents of a .perac-pack.json bundle
    Inspect {
        /// Path to .perac-pack.json bundle
        file: PathBuf,
    },
    /// Quarantine-audit and install a .perac-pack.json bundle into the workspace
    Install {
        /// Path to .perac-pack.json bundle
        file: PathBuf,
        /// Install pack assets into the workspace (dry-run otherwise)
        #[arg(long)]
        apply: bool,
        /// Allow installing even when non-waived Critical security findings exist
        #[arg(long)]
        allow_risky: bool,
    },
}

#[derive(Args)]
struct ProjectArgs {
    #[command(subcommand)]
    command: ProjectSubcommand,
}

#[derive(Subcommand)]
enum ProjectSubcommand {
    /// Detect repository tech stacks and recommend profiles, plugins, and skills
    Detect {
        /// Project directory to inspect
        #[arg(long, default_value = ".", value_name = "PATH")]
        dir: PathBuf,
    },
    /// Preview or write a repo-local perac.toml overlay manifest (dry-run by default)
    Init {
        /// Project directory where perac.toml is located
        #[arg(long, default_value = ".", value_name = "PATH")]
        dir: PathBuf,
        /// Workspace profile name (auto-detected from stack when omitted)
        #[arg(long)]
        profile: Option<String>,
        /// Plugin bundle(s) to include (auto-detected from stack when omitted)
        #[arg(long = "plugin", value_delimiter = ',')]
        plugins: Vec<String>,
        /// Target harness(es) for project-local sync
        #[arg(long = "target", value_enum, value_delimiter = ',')]
        targets: Vec<TargetArg>,
        /// Sync mode for project-local harnesses
        #[arg(long, value_enum, default_value_t = SyncModeArg::Full)]
        mode: SyncModeArg,
        /// Maximum carried standing context tokens allowed for this project
        #[arg(long)]
        budget_max: Option<usize>,
        /// Repo-relative guardrail policy TOML file (e.g. policies/guardrails.toml)
        #[arg(long, value_name = "REL")]
        guardrails: Option<String>,
        /// Write perac.toml to disk with backup if updating (dry-run otherwise)
        #[arg(long)]
        apply: bool,
    },
    /// Sync perac.toml profile and plugins into project-local harness directories
    Sync {
        /// Project directory containing perac.toml
        #[arg(long, default_value = ".", value_name = "PATH")]
        dir: PathBuf,
        /// Write portable project-local harness files (dry-run otherwise)
        #[arg(long)]
        apply: bool,
        /// Replace existing local files after creating timestamped backups
        #[arg(long)]
        force: bool,
    },
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Default)]
enum HookFormatArg {
    #[default]
    Auto,
    Claude,
    Gemini,
    Generic,
}

impl From<HookFormatArg> for HookFormat {
    fn from(value: HookFormatArg) -> Self {
        match value {
            HookFormatArg::Auto => HookFormat::Auto,
            HookFormatArg::Claude => HookFormat::Claude,
            HookFormatArg::Gemini => HookFormat::Gemini,
            HookFormatArg::Generic => HookFormat::Generic,
        }
    }
}

#[derive(Args)]
struct HookArgs {
    #[command(subcommand)]
    event: HookEventSubcommand,
}

#[derive(Subcommand)]
enum HookEventSubcommand {
    /// Evaluate pre-tool guardrails against JSON payload on stdin (exits 2 on block)
    PreTool {
        /// Output dialect for hook responses
        #[arg(long, value_enum, default_value_t = HookFormatArg::Auto)]
        format: HookFormatArg,
        /// Working directory override for repo-local guardrail discovery
        #[arg(long, value_name = "PATH")]
        cwd: Option<PathBuf>,
    },
    /// Suggest a matching skill as additionalContext on prompt submission
    PromptSubmit {
        /// Output dialect for hook responses
        #[arg(long, value_enum, default_value_t = HookFormatArg::Auto)]
        format: HookFormatArg,
    },
    /// Record post-tool telemetry event to .perac-telemetry/events.jsonl
    PostTool {
        /// Output dialect for hook responses
        #[arg(long, value_enum, default_value_t = HookFormatArg::Auto)]
        format: HookFormatArg,
    },
}

#[derive(Args)]
struct HooksArgs {
    #[command(subcommand)]
    command: HooksSubcommand,
}

#[derive(Subcommand)]
enum HooksSubcommand {
    /// Inspect PerAc hook installation status across harnesses
    Status {
        /// Target harness(es) to inspect
        #[arg(long = "target", value_enum, value_delimiter = ',')]
        targets: Vec<TargetArg>,
        /// Override destination directory (requires a single --target)
        #[arg(long)]
        dest: Option<PathBuf>,
    },
    /// Preview or install PerAc hooks in supported harness settings (dry-run by default)
    Install {
        /// Target harness(es) to configure
        #[arg(long = "target", value_enum, value_delimiter = ',')]
        targets: Vec<TargetArg>,
        /// Override destination directory (requires a single --target)
        #[arg(long)]
        dest: Option<PathBuf>,
        /// Write hook entries to harness settings.json with backup (dry-run otherwise)
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
struct HistoryArgs {
    /// Maximum number of snapshots to display
    #[arg(long, default_value_t = 30)]
    limit: usize,

    #[command(subcommand)]
    command: Option<HistorySubcommand>,
}

#[derive(Subcommand)]
enum HistorySubcommand {
    /// Compute a workspace health snapshot and append it if metrics changed
    Record,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Default)]
enum ReportFormatArg {
    #[default]
    Md,
    Svg,
    Json,
}

impl From<ReportFormatArg> for ReportFormat {
    fn from(value: ReportFormatArg) -> Self {
        match value {
            ReportFormatArg::Md => ReportFormat::Markdown,
            ReportFormatArg::Svg => ReportFormat::Svg,
            ReportFormatArg::Json => ReportFormat::Json,
        }
    }
}

#[derive(Args)]
struct ReportArgs {
    /// Report output format (global --json forces json)
    #[arg(long, value_enum, default_value_t = ReportFormatArg::Md)]
    format: ReportFormatArg,

    /// Write rendered report to FILE instead of stdout
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
}

enum CliError {
    Usage(String),
    Runtime(String),
    Silent(u8),
}

impl From<PeracError> for CliError {
    fn from(err: PeracError) -> Self {
        CliError::Runtime(err.to_string())
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let code = match dispatch(cli) {
        Ok(()) => 0,
        Err(CliError::Usage(msg)) => {
            eprintln!("error: {msg}");
            2
        }
        Err(CliError::Runtime(msg)) => {
            eprintln!("error: {msg}");
            1
        }
        Err(CliError::Silent(code)) => code,
    };
    let _ = io::stdout().flush();
    let _ = io::stderr().flush();
    ExitCode::from(code)
}

fn dispatch(cli: Cli) -> Result<(), CliError> {
    let ws_arg = cli.workspace.as_deref();
    let json = cli.json;

    match cli.command {
        Commands::Init(args) => run_init(ws_arg, json, args),
        Commands::Sync(args) => run_sync(ws_arg, json, args),
        Commands::Doctor(args) => run_doctor(ws_arg, json, args),
        Commands::Check(args) => run_check(ws_arg, json, args),
        Commands::Budget(args) => run_budget(ws_arg, json, args),
        Commands::Route(args) => run_route(ws_arg, json, args),
        Commands::Eval(args) => run_eval(ws_arg, json, args),
        Commands::Usage(args) => run_usage(ws_arg, json, args),
        Commands::Prune(args) => run_prune(ws_arg, json, args),
        Commands::Guide(args) => run_guide(ws_arg, json, args),
        Commands::Evolve(args) => run_evolve(ws_arg, json, args),
        Commands::New(args) => run_new(ws_arg, json, args),
        Commands::Mcp => run_mcp(ws_arg),
        Commands::Audit(args) => run_audit(ws_arg, json, args),
        Commands::Import(args) => run_import_cmd(ws_arg, json, args),
        Commands::Pack(args) => run_pack(ws_arg, json, args),
        Commands::Project(args) => run_project(ws_arg, json, args),
        Commands::Hook(args) => run_hook(ws_arg, args),
        Commands::Hooks(args) => run_hooks(ws_arg, json, args),
        Commands::History(args) => run_history(ws_arg, json, args),
        Commands::Report(args) => run_report(ws_arg, json, args),
    }
}

fn emit_json<T: Serialize>(value: &T) -> Result<(), CliError> {
    let text = serde_json::to_string_pretty(value).map_err(PeracError::from)?;
    println!("{text}");
    Ok(())
}

fn open_workspace(explicit: Option<&Path>) -> Result<Workspace, CliError> {
    let root = Workspace::resolve_default(explicit.map(Path::to_path_buf));
    Ok(Workspace::open(root)?)
}

fn resolve_targets_and_bases(
    targets: &[TargetArg],
    dest: Option<&Path>,
) -> Result<(Vec<HarnessKind>, BTreeMap<HarnessKind, PathBuf>), CliError> {
    let mut kinds = Vec::new();
    for &target in targets {
        match target {
            TargetArg::All => kinds.extend(HarnessKind::ALL),
            TargetArg::Claude => kinds.push(HarnessKind::Claude),
            TargetArg::Codex => kinds.push(HarnessKind::Codex),
            TargetArg::Cursor => kinds.push(HarnessKind::Cursor),
            TargetArg::Gemini => kinds.push(HarnessKind::Gemini),
            TargetArg::OpenCode => kinds.push(HarnessKind::OpenCode),
            TargetArg::Windsurf => kinds.push(HarnessKind::Windsurf),
            TargetArg::Cline => kinds.push(HarnessKind::Cline),
            TargetArg::Copilot => kinds.push(HarnessKind::Copilot),
        }
    }
    kinds.sort();
    kinds.dedup();

    let mut base_overrides = BTreeMap::new();
    if let Some(dest_path) = dest {
        if kinds.is_empty() {
            return Err(CliError::Usage(format!(
                "--dest requires a single --target <{}>",
                perac_core::HARNESS_NAMES.join("|")
            )));
        }
        if kinds.len() > 1 {
            return Err(CliError::Usage(
                "--dest can only be used with a single --target".to_string(),
            ));
        }
        base_overrides.insert(kinds[0], dest_path.to_path_buf());
    }

    Ok((kinds, base_overrides))
}

fn perac_mcp_spec(explicit_workspace: Option<&Path>, ws: &Workspace) -> McpServerSpec {
    let command = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "perac".to_string());
    let args = if explicit_workspace.is_some() {
        vec![
            "--workspace".to_string(),
            ws.root().to_string_lossy().into_owned(),
            "mcp".to_string(),
        ]
    } else {
        vec!["mcp".to_string()]
    };
    McpServerSpec {
        name: "perac".to_string(),
        command,
        args,
        env: BTreeMap::new(),
    }
}

#[derive(Serialize)]
struct InitJson<'a> {
    ok: bool,
    starter: bool,
    apply: bool,
    created: &'a [String],
    skipped: &'a [String],
    hook: &'a str,
    sync: &'a perac_core::SyncReport,
    doctor: &'a perac_core::DoctorReport,
    check: &'a perac_core::CheckReport,
}

fn run_init(explicit_ws: Option<&Path>, json: bool, args: InitArgs) -> Result<(), CliError> {
    if args.profile.is_some() && args.plugin.is_some() {
        return Err(CliError::Usage(
            "--profile and --plugin are mutually exclusive — choose one".to_string(),
        ));
    }
    let (targets, base_overrides) = resolve_targets_and_bases(&args.targets, args.dest.as_deref())?;
    let ws_root = Workspace::resolve_default(explicit_ws.map(Path::to_path_buf));
    let (ws, init_res) = starter::init_workspace_detailed(&ws_root, args.starter)?;

    let hook = starter::configure_git_hook(&ws, args.apply);
    let mcp_spec = perac_mcp_spec(explicit_ws, &ws);
    let sync_report = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: targets.clone(),
            base_overrides: base_overrides.clone(),
            profile: args.profile.clone(),
            plugin: args.plugin.clone(),
            mcp_servers: vec![mcp_spec],
            force: false,
            apply: args.apply,
            ..Default::default()
        },
    )?;

    let doctor_report = doctor::audit(
        &ws,
        &DoctorOptions {
            targets,
            base_overrides,
            expected_mcps: vec!["perac".to_string()],
            fix: false,
            apply: false,
        },
    )?;
    let check_report = checks::run(&ws);
    let ok = hook.ok && doctor_report.ok && check_report.ok;

    if json {
        emit_json(&InitJson {
            ok,
            starter: args.starter,
            apply: args.apply,
            created: &init_res.created,
            skipped: &init_res.skipped,
            hook: &hook.status,
            sync: &sync_report,
            doctor: &doctor_report,
            check: &check_report,
        })?;
        return if ok { Ok(()) } else { Err(CliError::Silent(1)) };
    }

    println!(
        "initialized {} ({} created, {} skipped){}",
        ws.root().display(),
        init_res.created.len(),
        init_res.skipped.len(),
        if args.apply { "" } else { " (dry run)" }
    );
    println!("hook: {}", hook.status);
    print_sync_summary(&sync_report);
    print_doctor_summary(&doctor_report);
    print_check_summary(&check_report, false);

    if !args.apply {
        println!("\ndry run — re-run with --apply to configure hooks, harness links, and MCP.");
    }

    if ok { Ok(()) } else { Err(CliError::Silent(1)) }
}

fn run_sync(explicit_ws: Option<&Path>, json: bool, args: SyncArgs) -> Result<(), CliError> {
    if args.profile.is_some() && args.plugin.is_some() {
        return Err(CliError::Usage(
            "--profile and --plugin are mutually exclusive — choose one".to_string(),
        ));
    }
    let (targets, base_overrides) = resolve_targets_and_bases(&args.targets, args.dest.as_deref())?;
    let ws = open_workspace(explicit_ws)?;
    let report = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets,
            base_overrides,
            profile: args.profile,
            plugin: args.plugin,
            mcp_servers: Vec::new(),
            mode: args.mode.into(),
            force: args.force,
            apply: args.apply,
            ..Default::default()
        },
    )?;

    if json {
        emit_json(&report)?;
    } else {
        print_sync_summary(&report);
        if !args.apply {
            println!("\ndry run — nothing changed. Re-run with --apply to apply links.");
        }
    }
    Ok(())
}

fn print_sync_summary(report: &perac_core::SyncReport) {
    if report.actions.is_empty() {
        println!("no harness actions planned");
    } else {
        for item in &report.actions {
            let suffix = item
                .backup
                .as_deref()
                .map(|b| format!(" (backup: {b})"))
                .unwrap_or_default();
            println!(
                "  {:<8} {:<24} {}{}",
                item.harness, item.action, item.asset, suffix
            );
        }
    }
    if !report.skipped.is_empty() {
        println!("skipped: {}", report.skipped.join(", "));
    }
    for warning in &report.warnings {
        eprintln!("! {warning}");
    }
}

fn run_doctor(explicit_ws: Option<&Path>, json: bool, args: DoctorArgs) -> Result<(), CliError> {
    let (targets, base_overrides) = resolve_targets_and_bases(&args.targets, args.dest.as_deref())?;
    let ws = open_workspace(explicit_ws)?;
    let report = doctor::audit(
        &ws,
        &DoctorOptions {
            targets,
            base_overrides,
            expected_mcps: vec!["perac".to_string()],
            fix: args.fix,
            apply: args.apply,
        },
    )?;

    if json {
        emit_json(&report)?;
    } else {
        print_doctor_summary(&report);
    }

    if report.errors.is_empty() {
        Ok(())
    } else {
        Err(CliError::Silent(1))
    }
}

fn print_doctor_summary(report: &perac_core::DoctorReport) {
    for h in &report.per_harness {
        println!(
            "  {:<8} present={:<5} linked={} missing={} dangling={} foreign={} copy={} drifted={} orphan={}",
            h.target,
            h.present,
            h.linked,
            h.missing,
            h.dangling,
            h.foreign,
            h.copy,
            h.drifted,
            h.orphan
        );
    }
    if !report.repairs.is_empty() {
        println!("repairs:");
        for r in &report.repairs {
            let state = if r.applied { "applied" } else { "planned" };
            let bak = r
                .backup
                .as_deref()
                .map(|b| format!(" (backup: {b})"))
                .unwrap_or_default();
            println!("  [{state}] {}: {} ({}){bak}", r.harness, r.asset, r.action);
        }
    }
    for w in &report.warnings {
        eprintln!("! {w}");
    }
    for e in &report.errors {
        eprintln!("✗ {e}");
    }
    println!(
        "hook: {}",
        if report.hook_enabled {
            "enabled"
        } else {
            "not enabled"
        }
    );
}

fn run_check(explicit_ws: Option<&Path>, json: bool, args: CheckArgs) -> Result<(), CliError> {
    let ws = open_workspace(explicit_ws)?;
    let report = checks::run(&ws);

    if json {
        emit_json(&report)?;
        return if report.ok {
            Ok(())
        } else {
            Err(CliError::Silent(1))
        };
    }

    print_check_summary(&report, args.quiet);
    if report.ok {
        Ok(())
    } else {
        Err(CliError::Silent(1))
    }
}

fn print_check_summary(report: &perac_core::CheckReport, quiet: bool) {
    if !report.ok {
        for problem in &report.problems {
            eprintln!("✗ {problem}");
        }
        for warning in &report.warnings {
            eprintln!("! {warning}");
        }
        eprintln!(
            "\n{} problem(s) in {} asset(s).",
            report.problems.len(),
            report.assets
        );
        return;
    }

    if quiet {
        return;
    }

    for warning in &report.warnings {
        eprintln!("! {warning}");
    }
    if report.warnings.is_empty() {
        println!("✓ {} asset(s) valid", report.assets);
    } else {
        println!(
            "✓ {} asset(s) valid, {} warning(s)",
            report.assets,
            report.warnings.len()
        );
    }
    for note in &report.notes {
        println!("\n{note}");
    }
}

#[derive(Serialize)]
struct BudgetJson {
    profile: Option<String>,
    #[serde(rename = "totalTokens")]
    total_tokens: usize,
    max: Option<usize>,
    over: bool,
    assets: Vec<BudgetItem>,
    profiles: Vec<ProfileBudget>,
    collisions: Vec<Collision>,
}

fn run_budget(explicit_ws: Option<&Path>, json: bool, args: BudgetArgs) -> Result<(), CliError> {
    if !args.threshold.is_finite() || !(0.0..=1.0).contains(&args.threshold) {
        return Err(CliError::Usage(format!(
            "--threshold \"{}\" must be between 0 and 1",
            args.threshold
        )));
    }
    let max_tokens = match args.max {
        None => None,
        Some(v) => {
            let parsed = usize::try_from(v).ok().filter(|&n| n > 0).ok_or_else(|| {
                CliError::Usage(format!("--max \"{v}\" must be a positive integer"))
            })?;
            Some(parsed)
        }
    };

    let ws = open_workspace(explicit_ws)?;
    let all = budget::measure(&ws);
    let selected = match args.profile.as_deref() {
        Some(profile) => budget::for_profile(&ws, &all, profile)?,
        None => all.clone(),
    };
    let active = budget::carried(&selected);
    let total_tokens = budget::total(&active);
    let collisions = budget::collisions(&active, args.threshold);
    let profiles = budget::by_profile(&ws, &all);
    let over = max_tokens.is_some_and(|limit| total_tokens > limit);

    if json {
        emit_json(&BudgetJson {
            profile: args.profile,
            total_tokens,
            max: max_tokens,
            over,
            assets: active,
            profiles,
            collisions,
        })?;
        if over {
            if let Some(limit) = max_tokens {
                eprintln!("over budget: {total_tokens} tokens, limit {limit}");
            }
            return Err(CliError::Silent(1));
        }
        return Ok(());
    }

    let profile_note = args
        .profile
        .as_deref()
        .map(|p| format!(" in profile {p}"))
        .unwrap_or_default();
    println!(
        "{} asset(s){profile_note} carry about {total_tokens} tokens of description\n",
        active.len()
    );
    for asset in &active {
        println!("  {:>4}  {}", asset.tokens, asset.path);
    }
    if args.profile.is_none() && !profiles.is_empty() {
        println!("\nby profile:");
        for entry in &profiles {
            println!(
                "  {:>4}  {} ({} asset(s))",
                entry.tokens, entry.profile, entry.assets
            );
        }
    }
    if collisions.is_empty() {
        println!(
            "\nno two descriptions overlap by {} or more",
            args.threshold
        );
    } else {
        println!(
            "\n{} pair(s) of descriptions overlap by {} or more:",
            collisions.len(),
            args.threshold
        );
        for pair in &collisions {
            println!("  {:.2}  {}  ~  {}", pair.similarity, pair.a, pair.b);
        }
    }

    if let Some(limit) = max_tokens
        && over
    {
        eprintln!("\nover budget: {total_tokens} tokens, limit {limit}");
        return Err(CliError::Silent(1));
    }
    Ok(())
}

#[derive(Serialize)]
struct RouteCheckJson<'a> {
    ok: bool,
    cases: usize,
    problems: &'a [String],
}

fn run_route(explicit_ws: Option<&Path>, json: bool, args: RouteArgs) -> Result<(), CliError> {
    if let Some(min_acc) = args.min
        && (!min_acc.is_finite() || !(0.0..=1.0).contains(&min_acc))
    {
        return Err(CliError::Usage(format!(
            "--min \"{min_acc}\" must be between 0 and 1"
        )));
    }
    if args.timeout == 0 {
        return Err(CliError::Usage(
            "--timeout must be a positive number of seconds".to_string(),
        ));
    }
    if args.model.as_deref().is_some_and(|m| m.trim().is_empty()) {
        return Err(CliError::Usage("--model cannot be empty".to_string()));
    }

    let ws = open_workspace(explicit_ws)?;
    let suite = route::load_cases(&ws);
    if !suite.problems.is_empty() {
        if args.check && json {
            emit_json(&RouteCheckJson {
                ok: false,
                cases: suite.cases.len(),
                problems: &suite.problems,
            })?;
        }
        for problem in &suite.problems {
            eprintln!("✗ {problem}");
        }
        return Err(CliError::Silent(1));
    }

    if args.check {
        if json {
            emit_json(&RouteCheckJson {
                ok: true,
                cases: suite.cases.len(),
                problems: &suite.problems,
            })?;
        } else if suite.cases.is_empty() {
            println!(
                "no routing cases yet — add evals/routes/<name>.md with lines like: - <prompt> -> skills/<name>"
            );
        } else {
            println!("✓ {} routing case(s) valid", suite.cases.len());
        }
        return Ok(());
    }

    let report = match args.model.as_deref() {
        Some(model) => {
            let provider = provider::create_provider(
                args.provider.into(),
                args.api_url.or(args.ollama_url),
                None,
            );
            route::run_model(&ws, &suite, provider.as_ref(), model, args.timeout)?
        }
        None => route::run_lexical(&ws, &suite),
    };

    if json {
        emit_json(&report)?;
    } else {
        println!("router: {}", report.router);
        println!(
            "{} of {} routed to the intended asset ({:.0}%)\n",
            report.right,
            report.total,
            report.accuracy * 100.0
        );
        for entry in report.results.iter().filter(|r| !r.ok) {
            println!("  ✗ {}", entry.prompt);
            println!(
                "      expected {}, got {}",
                entry.expected,
                entry.chosen.as_deref().unwrap_or("nothing")
            );
        }
        if !report.confusions.is_empty() {
            println!("\nwhere descriptions pull the wrong way:");
            for pair in &report.confusions {
                println!("  {}×  {}", pair.count, pair.pair);
            }
        }
        if report.right == report.total && report.total > 0 {
            println!("every case routes to its asset");
        }
    }

    if let Some(min_acc) = args.min
        && report.accuracy < min_acc
    {
        eprintln!(
            "\nbelow --min: {:.0}% < {:.0}%",
            report.accuracy * 100.0,
            min_acc * 100.0
        );
        return Err(CliError::Silent(1));
    }
    Ok(())
}

#[derive(Serialize)]
struct EvalListJson {
    tasks: Vec<perac_core::EvalTask>,
    problems: Vec<String>,
}

#[derive(Serialize)]
struct EvalCheckJson {
    ok: bool,
    tasks: usize,
    problems: Vec<String>,
}

#[derive(Serialize)]
struct EvalOverrideJson {
    #[serde(rename = "resultFile")]
    result_file: String,
    verdict: EvalVerdict,
    note: Option<String>,
}

fn run_eval(explicit_ws: Option<&Path>, json: bool, args: EvalArgs) -> Result<(), CliError> {
    let sub = args.command.unwrap_or(EvalSubcommand::List);

    match sub {
        EvalSubcommand::List => {
            let ws = open_workspace(explicit_ws)?;
            let set = evals::load_tasks(&ws);
            let has_problems = !set.problems.is_empty();
            if json {
                for p in &set.problems {
                    eprintln!("✗ {p}");
                }
                emit_json(&EvalListJson {
                    tasks: set.tasks,
                    problems: set.problems,
                })?;
                return if has_problems {
                    Err(CliError::Silent(1))
                } else {
                    Ok(())
                };
            }
            for p in &set.problems {
                eprintln!("✗ {p}");
            }
            if set.tasks.is_empty() {
                println!("no eval tasks yet — add evals/tasks/<name>.md");
            } else {
                for task in &set.tasks {
                    println!("{:<28} {:<24} runs {}", task.name, task.asset, task.repeats);
                }
            }
            if has_problems {
                Err(CliError::Silent(1))
            } else {
                Ok(())
            }
        }
        EvalSubcommand::Check => {
            let ws = open_workspace(explicit_ws)?;
            let set = evals::load_tasks(&ws);
            let mut problems = set.problems;
            let report = checks::run(&ws);
            for finding in report.details {
                if finding.rule == "eval evidence" && finding.severity == Severity::Problem {
                    problems.push(finding.message);
                }
            }
            let ok = problems.is_empty();
            if json {
                emit_json(&EvalCheckJson {
                    ok,
                    tasks: set.tasks.len(),
                    problems,
                })?;
                return if ok { Ok(()) } else { Err(CliError::Silent(1)) };
            }
            if ok {
                println!("✓ {} eval task(s) valid", set.tasks.len());
                Ok(())
            } else {
                for p in &problems {
                    eprintln!("✗ {p}");
                }
                Err(CliError::Silent(1))
            }
        }
        EvalSubcommand::Run {
            task,
            model,
            judge,
            provider,
            api_url,
            ollama_url,
            timeout,
        } => {
            if timeout == 0 {
                return Err(CliError::Usage(
                    "--timeout must be a positive number of seconds".to_string(),
                ));
            }
            if model.trim().is_empty() {
                return Err(CliError::Usage("--model cannot be empty".to_string()));
            }
            let ws = open_workspace(explicit_ws)?;
            let provider = provider::create_provider(provider.into(), api_url.or(ollama_url), None);
            let res = evals::run_and_judge(
                &ws,
                &task,
                provider.as_ref(),
                &EvalRunOptions {
                    model,
                    judge_model: judge,
                    timeout_secs: timeout,
                    date_override: None,
                },
            )?;
            if json {
                emit_json(&res)?;
            } else {
                println!(
                    "✓ {} ({}) — verdict: {} (judge: {})",
                    res.task, res.asset, res.judge.verdict, res.judge_model
                );
                println!("result saved: {}", res.result_file);
                if !res.judge.summary.is_empty() {
                    println!("summary: {}", res.judge.summary);
                }
            }
            Ok(())
        }
        EvalSubcommand::Override {
            result,
            verdict,
            note,
        } => {
            let ws = open_workspace(explicit_ws)?;
            let resolved_rel = if !result.contains('/')
                && !result.contains('\\')
                && ws
                    .confine(&format!("evals/results/{result}"))
                    .is_ok_and(|p| p.is_file())
            {
                format!("evals/results/{result}")
            } else {
                result
            };
            let verdict_val: EvalVerdict = verdict.into();
            let updated_abs =
                evals::override_verdict(&ws, &resolved_rel, verdict_val, note.as_deref())?;
            let result_file = ws.rel(&updated_abs);
            if json {
                emit_json(&EvalOverrideJson {
                    result_file,
                    verdict: verdict_val,
                    note,
                })?;
            } else {
                println!("✓ updated {result_file} (verdict: {verdict_val})");
            }
            Ok(())
        }
    }
}

#[derive(Serialize)]
struct UsageDefaultJson<'a> {
    #[serde(rename = "scannedFiles")]
    scanned_files: usize,
    #[serde(rename = "scannedLines")]
    scanned_lines: usize,
    #[serde(rename = "unsupportedSources")]
    unsupported_sources: &'a [String],
    usage: &'a [perac_core::UsageRow],
}

#[derive(Serialize)]
struct UsageUnusedJson<'a> {
    #[serde(rename = "scannedFiles")]
    scanned_files: usize,
    #[serde(rename = "scannedLines")]
    scanned_lines: usize,
    #[serde(rename = "staleDays")]
    stale_days: u64,
    #[serde(rename = "unsupportedSources")]
    unsupported_sources: &'a [String],
    unused: &'a [usage::UnusedAsset],
}

#[derive(Serialize)]
struct UsageDeprecatedJson<'a> {
    #[serde(rename = "scannedFiles")]
    scanned_files: usize,
    #[serde(rename = "scannedLines")]
    scanned_lines: usize,
    #[serde(rename = "unsupportedSources")]
    unsupported_sources: &'a [String],
    deprecated: &'a [usage::DeprecatedUsage],
}

fn run_usage(explicit_ws: Option<&Path>, json: bool, args: UsageArgs) -> Result<(), CliError> {
    let stale_days =
        text::parse_duration_days(&args.stale).map_err(|e| CliError::Usage(e.to_string()))?;
    if stale_days > 0 && !args.unused && !args.strict {
        return Err(CliError::Usage(
            "--stale narrows --unused — add --unused (or --strict) for the listing".to_string(),
        ));
    }

    let ws = open_workspace(explicit_ws)?;
    let source: UsageSource = args.source.into();
    let scan = usage::scan(
        &ws,
        &UsageOptions {
            days: args.days,
            source,
            roots: BTreeMap::new(),
            now_ms: None,
        },
    );

    if args.deprecated {
        let deprecated = usage::deprecated_usage(&ws, &scan);
        if json {
            emit_json(&UsageDeprecatedJson {
                scanned_files: scan.files,
                scanned_lines: scan.lines,
                unsupported_sources: &scan.unsupported_sources,
                deprecated: &deprecated,
            })?;
            return Ok(());
        }
        println!(
            "scanned {} transcript file(s) from {source}, {} line(s)\n",
            scan.files, scan.lines
        );
        if deprecated.is_empty() {
            println!("no asset is marked deprecated in INDEX.md");
        } else {
            for item in &deprecated {
                let last = item.last.as_deref().unwrap_or("never mentioned");
                println!("  {:<32} {:>5} hit(s)  {}", item.asset, item.hits, last);
            }
        }
        return Ok(());
    }

    let unused_only = args.unused || args.strict;
    if unused_only {
        let candidates = usage::unused_assets(&ws, &scan, stale_days, None);
        let active_count = candidates
            .iter()
            .filter(|c| c.status == Status::Active)
            .count();

        if json {
            emit_json(&UsageUnusedJson {
                scanned_files: scan.files,
                scanned_lines: scan.lines,
                stale_days,
                unsupported_sources: &scan.unsupported_sources,
                unused: &candidates,
            })?;
            if args.strict && active_count > 0 {
                eprintln!("--strict: {active_count} active asset(s) with no recorded use");
                return Err(CliError::Silent(1));
            }
            return Ok(());
        }

        println!(
            "scanned {} transcript file(s) from {source}, {} line(s)\n",
            scan.files, scan.lines
        );
        if candidates.is_empty() {
            println!("every asset has a recorded use");
        } else {
            println!("{} asset(s) with no recorded use:\n", candidates.len());
            for item in &candidates {
                let last = item
                    .last
                    .as_deref()
                    .map(|d| format!("last used {d}"))
                    .unwrap_or_else(|| "never".to_string());
                println!(
                    "  {:<32} {:<10} {:<22} {}",
                    item.asset, item.status, last, item.harnesses
                );
            }
        }
        if !scan.unsupported_sources.is_empty() {
            println!(
                "\nnote: transcript logs unsupported for: {}",
                scan.unsupported_sources.join(", ")
            );
        }
        if args.strict && active_count > 0 {
            eprintln!("\n--strict: {active_count} active asset(s) with no recorded use");
            return Err(CliError::Silent(1));
        }
        return Ok(());
    }

    if json {
        emit_json(&UsageDefaultJson {
            scanned_files: scan.files,
            scanned_lines: scan.lines,
            unsupported_sources: &scan.unsupported_sources,
            usage: &scan.rows,
        })?;
        return Ok(());
    }

    if scan.files == 0 {
        println!("no transcripts found for {source}");
    } else {
        println!(
            "scanned {} transcript file(s) from {source}, {} line(s)\n",
            scan.files, scan.lines
        );
        if scan.rows.is_empty() {
            println!("no skill or agent was loaded in these transcripts");
        } else {
            for row in &scan.rows {
                println!("  {:<7} {:<32} {:>5}", row.asset_type, row.name, row.count);
            }
        }
    }
    if !scan.unsupported_sources.is_empty() {
        println!(
            "\nnote: transcript logs unsupported for: {}",
            scan.unsupported_sources.join(", ")
        );
    }
    Ok(())
}

#[derive(Serialize)]
struct PruneJson<'a> {
    apply: bool,
    #[serde(rename = "scannedFiles")]
    scanned_files: usize,
    #[serde(rename = "staleDays")]
    stale_days: u64,
    #[serde(rename = "unsupportedSources")]
    unsupported_sources: &'a [String],
    cards: &'a [perac_core::PruneCard],
    applied: &'a [String],
}

fn run_prune(explicit_ws: Option<&Path>, json: bool, args: PruneArgs) -> Result<(), CliError> {
    let stale_days =
        text::parse_duration_days(&args.stale).map_err(|e| CliError::Usage(e.to_string()))?;
    let ws = open_workspace(explicit_ws)?;
    let source: UsageSource = args.source.into();
    let scan = usage::scan(
        &ws,
        &UsageOptions {
            days: args.days,
            source,
            roots: BTreeMap::new(),
            now_ms: None,
        },
    );

    let cards = prune::scorecard(&ws, &scan, stale_days, None);
    let applied = if args.apply {
        prune::apply_checked(&ws, &scan, &cards)?
    } else {
        Vec::new()
    };

    if json {
        emit_json(&PruneJson {
            apply: args.apply,
            scanned_files: scan.files,
            stale_days,
            unsupported_sources: &scan.unsupported_sources,
            cards: &cards,
            applied: &applied,
        })?;
        return Ok(());
    }

    println!(
        "scored {} asset(s) from {} transcript(s){}",
        cards.len(),
        scan.files,
        if stale_days > 0 {
            format!(" (stale threshold: {stale_days} day(s))")
        } else {
            String::new()
        }
    );
    if scan.files == 0 {
        eprintln!("! no transcripts found — showing dry-run scorecard without transcript evidence");
    }
    for card in &cards {
        let last = card.last.as_deref().unwrap_or("—");
        let verdict = match card.verdict {
            PruneVerdict::Keep => "keep",
            PruneVerdict::Narrow => "narrow",
            PruneVerdict::Deprecate => "deprecate",
        };
        println!(
            "  {:<9}  {:<30} {:>4} hit(s)  last {}",
            verdict, card.path, card.hits, last
        );
        println!("           {}", card.reason);
    }
    if args.apply {
        if applied.is_empty() {
            println!("\nnothing to update in INDEX.md");
        } else {
            println!("\nINDEX.md deprecated: {}", applied.join(", "));
        }
    } else {
        println!("\ndry run — re-run with --apply to mark deprecate verdicts in INDEX.md.");
    }
    Ok(())
}

fn run_guide(explicit_ws: Option<&Path>, json: bool, args: GuideArgs) -> Result<(), CliError> {
    if args.limit == 0 {
        return Err(CliError::Usage(
            "--limit must be a positive integer".to_string(),
        ));
    }
    if args.budget_limit == Some(0) {
        return Err(CliError::Usage(
            "--budget-limit must be a positive integer".to_string(),
        ));
    }
    if args.task.as_deref().is_some_and(|t| t.trim().is_empty()) {
        return Err(CliError::Usage("--task cannot be empty".to_string()));
    }

    let ws = open_workspace(explicit_ws)?;
    let guide_opts = GuideOptions {
        budget_limit: args.budget_limit,
        stale_days: 90,
        include_usage: args.usage,
        ..Default::default()
    };

    if let Some(task) = args.task.as_deref() {
        let guidance = guide::recommend_for_task(&ws, task, args.limit);
        if args.record {
            let _ = history::record_snapshot(&ws, &guide_opts)?;
        }
        if json {
            return emit_json(&guidance);
        }

        println!("task: {}\n", guidance.task);
        if guidance.recommendations.is_empty() {
            println!("no matching active skills or agents found");
        } else {
            println!("recommendations:");
            for rec in &guidance.recommendations {
                println!(
                    "  {:>3.0}%  {:<28} ({})  {}",
                    rec.confidence * 100.0,
                    rec.path,
                    rec.asset_type,
                    rec.description
                );
            }
        }
        if let Some(warning) = &guidance.ambiguity_warning {
            println!("\n! {warning}");
        }
        if !guidance.recommended_plugins.is_empty() {
            println!(
                "\nrecommended plugins: {}",
                guidance.recommended_plugins.join(", ")
            );
        }
        if !guidance.workflow.is_empty() {
            println!("\nsuggested workflow:");
            for step in &guidance.workflow {
                println!(
                    "  {}. [{}] {} — {}",
                    step.step, step.phase, step.asset_path, step.reason
                );
            }
        }
        return Ok(());
    }

    let report = guide::diagnose(&ws, &guide_opts)?;
    let recorded = if args.record {
        Some(history::record_snapshot(&ws, &guide_opts)?.1)
    } else {
        None
    };

    if json {
        return emit_json(&report);
    }

    println!(
        "Health Score: {}/100 ({})",
        report.health_score, report.grade
    );
    let routing_note = report
        .routing_accuracy
        .map(|a| format!(", routing {:.0}%", a * 100.0))
        .unwrap_or_default();
    println!(
        "{} active asset(s), {} token(s){routing_note}\n",
        report.active_assets, report.total_tokens
    );
    for pillar in &report.pillars {
        println!(
            "  {:<18} {:>2}/{:<2}  {}",
            pillar.pillar, pillar.score, pillar.max_score, pillar.summary
        );
    }
    if report.actions.is_empty() {
        println!("\nno prioritized actions — workspace is healthy");
    } else {
        println!("\nprioritized actions:");
        for action in &report.actions {
            let prio = match action.priority {
                ActionPriority::Critical => "critical",
                ActionPriority::High => "high",
                ActionPriority::Medium => "medium",
                ActionPriority::Low => "low",
            };
            println!(
                "  [{:<8}] {} — {} ({})",
                prio, action.title, action.reason, action.cli_command
            );
        }
    }
    if let Some(appended) = recorded {
        if appended {
            println!("\nrecorded snapshot to {}", history::HISTORY_REL_PATH);
        } else {
            println!("\nhistory snapshot unchanged (deduplicated)");
        }
    }
    Ok(())
}

fn validate_evolve_propose_args(args: &EvolveProposeArgs) -> Result<(), CliError> {
    if !args.threshold.is_finite() || !(0.0..=1.0).contains(&args.threshold) {
        return Err(CliError::Usage(format!(
            "--threshold \"{}\" must be between 0 and 1",
            args.threshold
        )));
    }
    if args.max == 0 {
        return Err(CliError::Usage(
            "--max must be a positive integer".to_string(),
        ));
    }
    if args.timeout == 0 {
        return Err(CliError::Usage(
            "--timeout must be a positive number of seconds".to_string(),
        ));
    }
    if args.model.as_deref().is_some_and(|m| m.trim().is_empty()) {
        return Err(CliError::Usage("--model cannot be empty".to_string()));
    }
    Ok(())
}

fn generate_evolution_plan(
    ws: &Workspace,
    args: &EvolveProposeArgs,
) -> Result<evolve::EvolutionPlan, CliError> {
    let provider_box = args.model.as_ref().map(|_| {
        provider::create_provider(
            args.provider.into(),
            args.api_url.clone().or_else(|| args.ollama_url.clone()),
            None,
        )
    });
    let plan = evolve::propose(
        ws,
        &ProposeOptions {
            model: args.model.clone(),
            timeout_secs: args.timeout,
            collision_threshold: args.threshold,
            max_proposals: args.max,
        },
        provider_box.as_deref(),
    )?;
    Ok(plan)
}

fn format_accuracy_pct(acc: Option<f64>) -> String {
    acc.map(|a| format!("{:.1}%", a * 100.0))
        .unwrap_or_else(|| "n/a".to_string())
}

fn run_evolve(explicit_ws: Option<&Path>, json: bool, args: EvolveArgs) -> Result<(), CliError> {
    let sub = args
        .command
        .unwrap_or(EvolveSubcommand::Propose(args.propose));

    match sub {
        EvolveSubcommand::Propose(propose) => {
            validate_evolve_propose_args(&propose)?;
            let ws = open_workspace(explicit_ws)?;
            let plan = generate_evolution_plan(&ws, &propose)?;

            if json {
                return emit_json(&plan);
            }

            println!("provider: {}", plan.provider);
            println!(
                "baseline: accuracy {}, {} collision(s)\n",
                format_accuracy_pct(plan.baseline_accuracy),
                plan.baseline_collisions
            );
            if plan.proposals.is_empty() {
                println!("no evolution proposals needed");
                return Ok(());
            }

            println!("{} proposal(s):", plan.proposals.len());
            for proposal in &plan.proposals {
                println!(
                    "\n  [{}] {} ({})",
                    proposal.id, proposal.title, proposal.target_file
                );
                println!(
                    "    metrics: accuracy {} -> {}, collisions {} -> {} (verified={})",
                    format_accuracy_pct(proposal.metrics.before_accuracy),
                    format_accuracy_pct(proposal.metrics.after_accuracy),
                    proposal.metrics.before_collisions,
                    proposal.metrics.after_collisions,
                    proposal.verified_improvement
                );
                println!("    rationale: {}", proposal.rationale);
                if let Some(before) = &proposal.before_text {
                    println!("    - {before}");
                }
                for line in proposal.after_text.lines() {
                    println!("    + {line}");
                }
            }
            Ok(())
        }
        EvolveSubcommand::Apply {
            propose,
            ids,
            apply,
        } => {
            validate_evolve_propose_args(&propose)?;
            if ids.iter().any(|id| id.trim().is_empty()) {
                return Err(CliError::Usage("--id cannot be empty".to_string()));
            }
            let ws = open_workspace(explicit_ws)?;
            let plan = generate_evolution_plan(&ws, &propose)?;

            let selected: Vec<evolve::EvolutionProposal> = if ids.is_empty() {
                plan.proposals
            } else {
                let requested: BTreeSet<&str> = ids.iter().map(|s| s.trim()).collect();
                let matched: Vec<_> = plan
                    .proposals
                    .into_iter()
                    .filter(|p| requested.contains(p.id.as_str()))
                    .collect();
                let matched_ids: BTreeSet<&str> = matched.iter().map(|p| p.id.as_str()).collect();
                let missing: Vec<&str> = requested
                    .into_iter()
                    .filter(|id| !matched_ids.contains(id))
                    .collect();
                if !missing.is_empty() {
                    return Err(CliError::Runtime(format!(
                        "unknown proposal id(s): {}",
                        missing.join(", ")
                    )));
                }
                matched
            };

            let report = evolve::apply(&ws, &selected, apply)?;
            if json {
                return emit_json(&report);
            }

            if report.applied_proposals.is_empty() {
                println!("no evolution proposals to apply");
                return Ok(());
            }
            let verb = if report.apply { "applied" } else { "planned" };
            println!(
                "{verb} {} proposal(s) touching {} file(s):",
                report.applied_proposals.len(),
                report.touched_files.len()
            );
            for id in &report.applied_proposals {
                println!("  proposal: {id}");
            }
            for path in &report.touched_files {
                println!("  file:     {path}");
            }
            if let Some(rec_id) = &report.record_id {
                println!(
                    "snapshot: .perac-evolution/{rec_id}.json (rollback: perac evolve rollback {rec_id} --apply)"
                );
            }
            if !report.apply {
                println!("\ndry run — nothing changed. Re-run with --apply to write changes.");
            }
            Ok(())
        }
        EvolveSubcommand::Mine {
            days,
            min_count,
            max,
            source,
        } => {
            if min_count == 0 {
                return Err(CliError::Usage(
                    "--min-count must be a positive integer".to_string(),
                ));
            }
            if max == 0 {
                return Err(CliError::Usage(
                    "--max must be a positive integer".to_string(),
                ));
            }
            let ws = open_workspace(explicit_ws)?;
            let report = evolve::mine_gaps(
                &ws,
                &GapMineOptions {
                    source: source.into(),
                    roots: BTreeMap::new(),
                    min_count,
                    max_gaps: max,
                    days,
                },
            );
            if json {
                return emit_json(&report);
            }

            println!(
                "scanned {} transcript file(s), extracted {} user prompt(s)\n",
                report.scanned_files, report.extracted_prompts
            );
            if report.gaps.is_empty() {
                println!("no recurring uncovered skill gaps found");
                return Ok(());
            }
            println!("{} discovered skill gap(s):", report.gaps.len());
            for gap in &report.gaps {
                println!(
                    "\n  {} ({} occurrence(s), cluster: \"{}\")",
                    gap.suggested_name, gap.occurrences, gap.cluster
                );
                if let Some(nearest) = &gap.nearest_asset {
                    println!("    nearest: {nearest} (coverage {:.2})", gap.nearest_score);
                }
                println!("    suggested description: {}", gap.suggested_description);
                for sample in &gap.sample_prompts {
                    println!("    - {sample}");
                }
            }
            Ok(())
        }
        EvolveSubcommand::History => {
            let ws = open_workspace(explicit_ws)?;
            let records = evolve::history(&ws)?;
            if json {
                return emit_json(&records);
            }
            if records.is_empty() {
                println!("no evolution history recorded yet");
                return Ok(());
            }
            for rec in &records {
                let state = if rec.rolled_back {
                    "rolled-back"
                } else {
                    "applied"
                };
                println!(
                    "  {}  {:<11}  {}  {}",
                    rec.id, state, rec.timestamp, rec.summary
                );
            }
            Ok(())
        }
        EvolveSubcommand::Rollback { id, apply } => {
            let ws = open_workspace(explicit_ws)?;
            let report = evolve::rollback(&ws, &id, apply)?;
            if json {
                return emit_json(&report);
            }
            let verb = if report.apply {
                "rolled back"
            } else {
                "planned rollback of"
            };
            println!("{verb} evolution {}", report.record_id);
            for path in &report.restored_files {
                println!("  restore: {path}");
            }
            for path in &report.deleted_files {
                println!("  delete:  {path}");
            }
            if !report.apply {
                println!("\ndry run — nothing changed. Re-run with --apply to restore files.");
            }
            Ok(())
        }
    }
}

fn run_new(explicit_ws: Option<&Path>, json: bool, args: NewArgs) -> Result<(), CliError> {
    let ws = open_workspace(explicit_ws)?;
    let res = scaffold::create_asset(
        &ws,
        &ScaffoldOptions {
            asset_type: args.asset_type.into(),
            name: args.name,
            description: args.description,
            harnesses: args.harnesses,
            with_eval: args.with_eval,
        },
    )?;

    if json {
        return emit_json(&res);
    }

    println!("created {} ({})", res.path, res.entry_file);
    if let Some(task) = &res.eval_task {
        println!("created eval task: {task}");
    }
    if let Some(route_file) = &res.route_file {
        println!("updated routes:    {route_file}");
    }
    if res.index_updated {
        println!("updated INDEX.md");
    }
    Ok(())
}

fn run_mcp(explicit_ws: Option<&Path>) -> Result<(), CliError> {
    let ws = open_workspace(explicit_ws)?;
    let stdin = io::stdin();
    let stdout = io::stdout();
    mcp::serve_stdio(&ws, stdin.lock(), stdout.lock())?;
    Ok(())
}

fn run_audit(explicit_ws: Option<&Path>, json: bool, args: AuditArgs) -> Result<(), CliError> {
    let report = match args.path.as_deref() {
        Some(path) => audit::scan_path(path)?,
        None => {
            let ws = open_workspace(explicit_ws)?;
            audit::scan_workspace(&ws)?
        }
    };
    let failed = audit::fails_threshold(&report, args.min_score, args.fail_on.map(Into::into));

    if json {
        emit_json(&report)?;
    } else {
        println!(
            "Trust Score: {}/100 ({}) — {} file(s) scanned, {} finding(s) ({} waived)",
            report.trust_score,
            report.grade,
            report.files_scanned,
            report.findings.len(),
            report.waived_count
        );
        for finding in &report.findings {
            let sev = match finding.severity {
                AuditSeverity::Critical => "critical",
                AuditSeverity::High => "high",
                AuditSeverity::Medium => "medium",
                AuditSeverity::Low => "low",
            };
            let loc = finding
                .line
                .map(|l| format!("{}:{l}", finding.path))
                .unwrap_or_else(|| finding.path.clone());
            let waived_tag = if finding.waived { " [waived]" } else { "" };
            println!(
                "  [{:<8}] {} ({loc}){waived_tag} — {}",
                sev, finding.rule_id, finding.message
            );
            println!("             remediation: {}", finding.remediation);
        }
    }

    if failed {
        let active_findings = report.findings.iter().filter(|f| !f.waived).count();
        eprintln!(
            "audit threshold failed (trust score {}/100, {active_findings} active finding(s))",
            report.trust_score
        );
        return Err(CliError::Silent(1));
    }
    Ok(())
}

fn run_import_cmd(
    explicit_ws: Option<&Path>,
    json: bool,
    args: ImportArgs,
) -> Result<(), CliError> {
    let ws = open_workspace(explicit_ws)?;
    execute_import(
        &ws,
        json,
        ImportOptions {
            source: args.source,
            name_override: args.name,
            subpath: args.subpath,
            git_ref: args.git_ref,
            apply: args.apply,
            allow_risky: args.allow_risky,
        },
    )
}

fn execute_import(ws: &Workspace, json: bool, opts: ImportOptions) -> Result<(), CliError> {
    let report = import::run_import(ws, &opts)?;

    if json {
        emit_json(&report)?;
    } else {
        let mode_label = if report.applied {
            "applied"
        } else if report.blocked_by_security && opts.apply {
            "blocked"
        } else {
            "dry run"
        };
        println!(
            "import ({mode_label}) from {} — trust {}/100 ({}), {} asset(s)",
            report.source,
            report.audit.trust_score,
            report.audit.grade,
            report.assets.len()
        );
        for asset in &report.assets {
            println!(
                "  {:<6} {} (+{} token(s))",
                asset.asset_type, asset.target_path, asset.token_delta
            );
            for note in &asset.normalized_notes {
                println!("         note: {note}");
            }
        }
        if !report.new_collisions.is_empty() {
            println!("new description collisions:");
            for pair in &report.new_collisions {
                println!("  {:.2}  {}  ~  {}", pair.similarity, pair.a, pair.b);
            }
        }
        if let (Some(before), Some(after)) =
            (report.route_accuracy_before, report.route_accuracy_after)
        {
            println!(
                "routing accuracy: {:.1}% -> {:.1}%",
                before * 100.0,
                after * 100.0
            );
        }
        for warning in &report.warnings {
            eprintln!("! {warning}");
        }
        if !opts.apply {
            println!("\ndry run — nothing changed. Re-run with --apply to install.");
        }
    }

    if report.blocked_by_security && opts.apply {
        eprintln!(
            "import blocked: critical security findings detected (re-run with --allow-risky to override)"
        );
        return Err(CliError::Silent(1));
    }
    Ok(())
}

#[derive(Serialize)]
struct PackExportJson {
    out: String,
    name: String,
    version: u32,
    trust_score: u8,
    assets: usize,
}

fn write_output_file(path: &Path, content: &str) -> Result<(), CliError> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && (meta.file_type().is_symlink() || !meta.is_file())
    {
        return Err(CliError::Runtime(format!(
            "output path \"{}\" must be a regular file, not a symlink or directory",
            path.display()
        )));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(PeracError::from)?;
    }
    let normalized = if content.ends_with('\n') {
        content.to_string()
    } else {
        format!("{content}\n")
    };
    fs::write(path, normalized.as_bytes()).map_err(PeracError::from)?;
    Ok(())
}

fn run_pack(explicit_ws: Option<&Path>, json: bool, args: PackArgs) -> Result<(), CliError> {
    match args.command {
        PackSubcommand::Export {
            profile,
            plugin,
            name,
            description,
            allow_risky,
            out,
        } => {
            if profile.is_some() && plugin.is_some() {
                return Err(CliError::Usage(
                    "--profile and --plugin are mutually exclusive — choose one".to_string(),
                ));
            }
            let ws = open_workspace(explicit_ws)?;
            let pack = pack::export_pack(
                &ws,
                &PackExportOptions {
                    name,
                    description,
                    profile,
                    plugin,
                    allow_risky,
                },
            )?;
            let rendered = serde_json::to_string_pretty(&pack).map_err(PeracError::from)?;
            if let Some(out_path) = out {
                write_output_file(&out_path, &rendered)?;
                if json {
                    emit_json(&PackExportJson {
                        out: out_path.to_string_lossy().into_owned(),
                        name: pack.name,
                        version: pack.version,
                        trust_score: pack.trust_score,
                        assets: pack.assets.len(),
                    })?;
                } else {
                    println!(
                        "exported pack \"{}\" ({} asset(s), trust {}/100) to {}",
                        pack.name,
                        pack.assets.len(),
                        pack.trust_score,
                        out_path.display()
                    );
                }
            } else {
                println!("{rendered}");
            }
            Ok(())
        }
        PackSubcommand::Inspect { file } => {
            let pack = pack::load_and_verify_pack(&file)?;
            if json {
                emit_json(&pack)?;
            } else {
                println!(
                    "Pack: {} (v{}, trust {}/100, created {})",
                    pack.name, pack.version, pack.trust_score, pack.created_at
                );
                println!("Description: {}", pack.description);
                if !pack.profiles.is_empty() {
                    println!("Profiles: {}", pack.profiles.join(", "));
                }
                if !pack.plugins.is_empty() {
                    println!("Plugins:  {}", pack.plugins.join(", "));
                }
                println!("{} asset(s):", pack.assets.len());
                for asset in &pack.assets {
                    println!(
                        "  {:<6} {:<30} {} file(s)  sha256:{}",
                        asset.asset_type,
                        asset.path,
                        asset.files.len(),
                        &asset.sha256[..12.min(asset.sha256.len())]
                    );
                }
            }
            Ok(())
        }
        PackSubcommand::Install {
            file,
            apply,
            allow_risky,
        } => {
            let ws = open_workspace(explicit_ws)?;
            execute_import(
                &ws,
                json,
                ImportOptions {
                    source: file.to_string_lossy().into_owned(),
                    name_override: None,
                    subpath: None,
                    git_ref: None,
                    apply,
                    allow_risky,
                },
            )
        }
    }
}

#[derive(Serialize)]
struct ProjectInitJson {
    path: String,
    apply: bool,
    wrote: bool,
    manifest: ProjectManifest,
    toml: String,
}

fn open_project_workspace(explicit_ws: Option<&Path>, dir: &Path) -> Result<Workspace, CliError> {
    if explicit_ws.is_some() {
        return open_workspace(explicit_ws);
    }
    if let Ok(Some(manifest)) = project::load_manifest(dir)
        && let Some(ref ws_override) = manifest.workspace
    {
        let candidate = Path::new(ws_override);
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            dir.join(candidate)
        };
        return Ok(Workspace::open(resolved)?);
    }
    open_workspace(None)
}

fn run_project(explicit_ws: Option<&Path>, json: bool, args: ProjectArgs) -> Result<(), CliError> {
    match args.command {
        ProjectSubcommand::Detect { dir } => {
            if !dir.is_dir() {
                return Err(CliError::Runtime(format!(
                    "project directory \"{}\" does not exist or is not a directory",
                    dir.display()
                )));
            }
            let ws = open_workspace(explicit_ws)?;
            let detection = project::detect_stack(&dir, &ws);
            if json {
                emit_json(&detection)?;
            } else if detection.detected_stacks.is_empty() {
                println!("no known project stacks detected in {}", dir.display());
            } else {
                println!("detected stacks: {}", detection.detected_stacks.join(", "));
                if let Some(ref prof) = detection.recommended_profile {
                    println!("recommended profile: {prof}");
                }
                if !detection.recommended_plugins.is_empty() {
                    println!(
                        "recommended plugins: {}",
                        detection.recommended_plugins.join(", ")
                    );
                }
                if !detection.recommended_skills.is_empty() {
                    println!(
                        "recommended skills:  {}",
                        detection.recommended_skills.join(", ")
                    );
                }
            }
            Ok(())
        }
        ProjectSubcommand::Init {
            dir,
            profile,
            plugins,
            targets,
            mode,
            budget_max,
            guardrails,
            apply,
        } => {
            if budget_max == Some(0) {
                return Err(CliError::Usage(
                    "--budget-max must be a positive integer".to_string(),
                ));
            }
            let (harnesses, _) = resolve_targets_and_bases(&targets, None)?;
            let ws = open_workspace(explicit_ws)?;
            let detected =
                (profile.is_none() || plugins.is_empty()).then(|| project::detect_stack(&dir, &ws));
            let resolved_profile = profile.or_else(|| {
                detected
                    .as_ref()
                    .and_then(|d| d.recommended_profile.clone())
            });
            let resolved_plugins = if plugins.is_empty() {
                detected.map(|d| d.recommended_plugins).unwrap_or_default()
            } else {
                plugins
            };

            let manifest = ProjectManifest {
                version: 1,
                workspace: None,
                profile: resolved_profile,
                plugins: resolved_plugins,
                harnesses,
                sync_mode: mode.into(),
                budget_max,
                guardrails,
            };
            let (manifest_path, rendered, wrote) =
                project::init_project(&dir, &ws, &manifest, apply)?;

            if json {
                emit_json(&ProjectInitJson {
                    path: manifest_path.to_string_lossy().into_owned(),
                    apply,
                    wrote,
                    manifest,
                    toml: rendered,
                })?;
            } else {
                let verb = if wrote {
                    "wrote"
                } else if apply {
                    "unchanged"
                } else {
                    "planned"
                };
                println!("{verb} {}", manifest_path.display());
                println!("\n{}", rendered.trim_end());
                if !apply {
                    println!(
                        "\ndry run — nothing changed. Re-run with --apply to write perac.toml."
                    );
                }
            }
            Ok(())
        }
        ProjectSubcommand::Sync { dir, apply, force } => {
            let ws = open_project_workspace(explicit_ws, &dir)?;
            let report = project::sync_project(&ws, &dir, apply, force)?;

            if json {
                emit_json(&report)?;
            } else {
                println!(
                    "project {} (mode: {}, carried {} / full {} token(s), budget_ok={})",
                    report.project_dir,
                    report.sync_mode,
                    report.carried_tokens,
                    report.full_tokens,
                    report.budget_ok
                );
                print_sync_summary(&report.sync);
                if !apply {
                    println!(
                        "\ndry run — nothing changed. Re-run with --apply to write project files."
                    );
                }
            }

            if !report.budget_ok {
                eprintln!(
                    "project budget exceeded: carried {} token(s) exceeds budget_max",
                    report.carried_tokens
                );
                return Err(CliError::Silent(1));
            }
            Ok(())
        }
    }
}

fn read_stdin_json_payload() -> Result<serde_json::Value, CliError> {
    let mut raw = String::new();
    io::stdin()
        .read_to_string(&mut raw)
        .map_err(PeracError::from)?;
    if raw.trim().is_empty() {
        Ok(serde_json::json!({}))
    } else {
        Ok(serde_json::from_str(&raw).map_err(PeracError::from)?)
    }
}

fn run_hook(explicit_ws: Option<&Path>, args: HookArgs) -> Result<(), CliError> {
    let payload = read_stdin_json_payload()?;
    let ws = open_workspace(explicit_ws)?;

    let outcome = match args.event {
        HookEventSubcommand::PreTool { format, cwd } => {
            hooks::handle_pre_tool(&ws, &payload, format.into(), cwd.as_deref())?
        }
        HookEventSubcommand::PromptSubmit { format } => {
            hooks::handle_prompt_submit(&ws, &payload, format.into())?
        }
        HookEventSubcommand::PostTool { .. } => hooks::handle_post_tool(&ws, &payload)?,
    };

    if let Some(ref msg) = outcome.stderr_message {
        eprintln!("{msg}");
    }
    let compact = serde_json::to_string(&outcome.stdout_json).map_err(PeracError::from)?;
    println!("{compact}");

    if outcome.exit_code != 0 {
        return Err(CliError::Silent(
            u8::try_from(outcome.exit_code).unwrap_or(1),
        ));
    }
    Ok(())
}

fn run_hooks(_explicit_ws: Option<&Path>, json: bool, args: HooksArgs) -> Result<(), CliError> {
    match args.command {
        HooksSubcommand::Status { targets, dest } => {
            let (kinds, base_overrides) = resolve_targets_and_bases(&targets, dest.as_deref())?;
            let statuses = hooks::hooks_status(&kinds, &base_overrides);
            if json {
                emit_json(&statuses)?;
            } else {
                print_hook_statuses(&statuses);
            }
            Ok(())
        }
        HooksSubcommand::Install {
            targets,
            dest,
            apply,
        } => {
            let (kinds, base_overrides) = resolve_targets_and_bases(&targets, dest.as_deref())?;
            let ws = open_workspace(_explicit_ws)?;
            let statuses = hooks::install_hooks(&ws, &kinds, &base_overrides, apply)?;
            if json {
                emit_json(&statuses)?;
            } else {
                print_hook_statuses(&statuses);
                if !apply {
                    println!(
                        "\ndry run — nothing changed. Re-run with --apply to write hook entries."
                    );
                }
            }
            Ok(())
        }
    }
}

fn print_hook_statuses(statuses: &[perac_core::HookInstallStatus]) {
    for status in statuses {
        let bak = status
            .backup
            .as_deref()
            .map(|b| format!(" (backup: {b})"))
            .unwrap_or_default();
        let note = status
            .note
            .as_deref()
            .map(|n| format!(" — {n}"))
            .unwrap_or_default();
        println!(
            "  {:<8} supported={:<5} installed={:<5} {}{bak}{note}",
            status.harness, status.supported, status.installed, status.action
        );
    }
}

#[derive(Serialize)]
struct HistoryRecordJson {
    snapshot: perac_core::HistorySnapshot,
    appended: bool,
}

fn run_history(explicit_ws: Option<&Path>, json: bool, args: HistoryArgs) -> Result<(), CliError> {
    let ws = open_workspace(explicit_ws)?;
    match args.command {
        Some(HistorySubcommand::Record) => {
            let (snapshot, appended) = history::record_snapshot(&ws, &GuideOptions::default())?;
            if json {
                emit_json(&HistoryRecordJson { snapshot, appended })?;
            } else {
                let state = if appended {
                    "recorded snapshot"
                } else {
                    "snapshot unchanged (deduplicated)"
                };
                println!(
                    "{state}: {}/100 ({}), trust {}/100, {} asset(s), {} token(s), {} blocked guardrail(s)",
                    snapshot.health_score,
                    snapshot.grade,
                    snapshot.trust_score,
                    snapshot.active_assets,
                    snapshot.total_tokens,
                    snapshot.blocked_guardrails
                );
            }
            Ok(())
        }
        None => {
            let snapshots = history::list_history(&ws, args.limit);
            if json {
                emit_json(&snapshots)?;
            } else if snapshots.is_empty() {
                println!(
                    "no health history recorded yet — run `perac history record` or `perac guide --record`"
                );
            } else {
                for snap in &snapshots {
                    let acc = format_accuracy_pct(snap.routing_accuracy);
                    println!(
                        "  {}  {:>3}/100 ({})  trust {:>3}  route {:>5}  {:>4} tok  blocked {}",
                        snap.ts,
                        snap.health_score,
                        snap.grade,
                        snap.trust_score,
                        acc,
                        snap.total_tokens,
                        snap.blocked_guardrails
                    );
                }
            }
            Ok(())
        }
    }
}

fn run_report(explicit_ws: Option<&Path>, json: bool, args: ReportArgs) -> Result<(), CliError> {
    let effective = if json {
        ReportFormat::Json
    } else {
        args.format.into()
    };
    let ws = open_workspace(explicit_ws)?;
    let report = report::build_report(&ws, &GuideOptions::default())?;

    let rendered = match effective {
        ReportFormat::Markdown => report::render_markdown(&report),
        ReportFormat::Svg => report::render_svg_badge(&report),
        ReportFormat::Json => serde_json::to_string_pretty(&report).map_err(PeracError::from)?,
    };

    if let Some(out_path) = args.out {
        write_output_file(&out_path, &rendered)?;
        if json {
            emit_json(&report)?;
        } else {
            let fmt_name = match effective {
                ReportFormat::Markdown => "markdown",
                ReportFormat::Svg => "svg",
                ReportFormat::Json => "json",
            };
            println!("wrote {fmt_name} report to {}", out_path.display());
        }
    } else {
        println!("{}", rendered.trim_end_matches('\n'));
    }
    Ok(())
}
