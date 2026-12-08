//! Pure domain library for the PerAc control plane and harness manager.

pub mod audit;
pub mod budget;
pub mod catalog;
pub mod checks;
pub mod doctor;
pub mod evals;
pub mod evolve;
pub mod guide;
pub mod harness;
pub mod history;
pub mod hooks;
pub mod import;
pub mod index;
pub mod link_state;
pub mod mcp;
pub mod pack;
pub mod plugins;
pub mod profiles;
pub mod project;
pub mod provider;
pub mod prune;
pub mod report;
pub mod route;
pub mod scaffold;
pub mod starter;
pub mod sync;
pub mod text;
pub mod usage;
pub mod workspace;

pub use audit::{AuditFinding, AuditReport, AuditSeverity};
pub use budget::{BudgetItem, Collision, ProfileBudget};
pub use catalog::{Asset, AssetType, Catalog};
pub use checks::{CheckReport, Finding, Severity};
pub use doctor::{DoctorOptions, DoctorReport, HarnessHealth, RepairItem};
pub use evals::{
    CriterionGrade, EvalResultSummary, EvalRunOptions, EvalRunResult, EvalTask, EvalTaskSet,
    EvalVerdict, JudgeVerdict,
};
pub use evolve::{
    EvolutionApplyReport, EvolutionPlan, EvolutionProposal, EvolutionRecord, FileSnapshot,
    GapMineOptions, GapReport, ProposalKind, ProposalMetrics, ProposeOptions, RollbackReport,
    SkillGap,
};
pub use guide::{
    ActionPriority, AssetRecommendation, GuideOptions, GuideReport, GuidedAction, GuidedActionKind,
    PillarScore, TaskGuidance, WorkflowStep,
};
pub use harness::{
    HarnessAdapter, HarnessKind, HarnessScope, McpCheckState, McpRegistrationStatus, McpServerSpec,
};
pub use history::{HISTORY_REL_PATH, HistorySnapshot};
pub use hooks::{
    GuardrailAction, GuardrailPolicy, GuardrailRule, HookFormat, HookInstallStatus, HookOutcome,
    TelemetryEvent,
};
pub use import::{ImportOptions, ImportReport, ImportedAssetPreview, run_import};
pub use index::{IndexRow, IndexTable, Status};
pub use link_state::LinkStatus;
pub use pack::{
    PACK_VERSION, PackAsset, PackExportOptions, PackFile, PeracPack, export_pack,
    load_and_verify_pack,
};
pub use plugins::PluginBundle;
pub use profiles::Profile;
pub use project::{ProjectManifest, ProjectSyncReport, StackDetection};
pub use provider::{
    GenerateRequest, LlmProvider, OllamaProvider, OpenAiCompatProvider, ProviderKind,
    create_provider,
};
pub use prune::{PruneCard, PruneVerdict};
pub use report::{ReportFormat, WorkspaceReport};
pub use route::{ConfusionPair, RouteCase, RouteCaseResult, RouteReport, RouteSuite};
pub use scaffold::{ScaffoldOptions, ScaffoldResult};
pub use starter::{
    HookConfigReport, InitResult, configure_git_hook, init_workspace, init_workspace_detailed,
};
pub use sync::{SyncAction, SyncMode, SyncOptions, SyncReport};
pub use usage::{UsageOptions, UsageRow, UsageScan, UsageSource};
pub use workspace::{HARNESS_NAMES, Workspace, parse_frontmatter};

/// Errors returned by `perac-core` operations.
#[derive(Debug, thiserror::Error)]
pub enum PeracError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("toml decode error: {0}")]
    TomlDe(#[from] toml::de::Error),
    #[error("toml encode error: {0}")]
    TomlSer(#[from] toml::ser::Error),
    #[error("path \"{0}\" escapes workspace root or is invalid")]
    PathConfinement(String),
    #[error("unknown status \"{0}\" — expected active, trial, deprecated")]
    InvalidStatus(String),
    #[error("{0}")]
    Profile(String),
    #[error("{0}")]
    Validation(String),
    #[error("{0}")]
    Provider(String),
    #[error("{0}")]
    Other(String),
}
