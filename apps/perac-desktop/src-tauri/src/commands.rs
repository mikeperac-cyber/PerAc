use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use perac_core::audit;
use perac_core::budget::{self, Collision, ProfileBudget};
use perac_core::checks::{self, CheckReport};
use perac_core::doctor::{self, DoctorOptions, DoctorReport};
use perac_core::evals::{
    self, EvalResultSummary, EvalRunOptions, EvalRunResult, EvalTask, EvalVerdict,
};
use perac_core::evolve::{
    self, EvolutionApplyReport, EvolutionPlan, EvolutionProposal, EvolutionRecord, GapMineOptions,
    GapReport, ProposeOptions, RollbackReport,
};
use perac_core::guide::{self, GuideOptions, GuideReport, TaskGuidance};
use perac_core::harness::HarnessKind;
use perac_core::plugins::{self, PluginBundle};
use perac_core::provider::{self, LlmProvider, OllamaProvider, ProviderKind};
use perac_core::prune::{self, PruneCard};
use perac_core::route::{self, RouteCase, RouteReport};
use perac_core::scaffold::{self, ScaffoldOptions, ScaffoldResult};
use perac_core::starter;
use perac_core::sync::{self, SyncOptions, SyncReport};
use perac_core::usage::{self, UsageOptions, UsageScan, UsageSource};
use perac_core::{
    AssetType, BudgetItem, Catalog, IndexRow, IndexTable, Profile, Status, Workspace,
    parse_frontmatter, text,
};
use serde::{Deserialize, Serialize};
use tauri_plugin_opener::OpenerExt;

use crate::state::{AppSettings, AppState};

const COLLISION_THRESHOLD: f64 = 0.5;

/// Onboarding/readiness state for the configured workspace path.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WorkspaceStatus {
    Ready {
        path: String,
    },
    #[serde(rename_all = "camelCase")]
    Uninitialized {
        suggested_path: String,
    },
}

/// Overview dashboard payload aggregating check findings, harness health, token budgets, and guide score.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewDto {
    pub workspace_path: String,
    pub checks: CheckReport,
    pub doctor: DoctorReport,
    pub total_tokens: usize,
    pub active_assets: usize,
    pub profile_budgets: Vec<ProfileBudget>,
    pub collisions: Vec<Collision>,
    pub guide: GuideReport,
}

/// Enriched asset entry shown in the Catalogue & Profiles view.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueAssetDto {
    pub path: String,
    pub asset_type: AssetType,
    pub name: String,
    pub description: String,
    pub status: Status,
    pub harnesses: Vec<String>,
    pub tokens: usize,
}

/// Profile summary shown in the Catalogue & Profiles view.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueProfileDto {
    pub name: String,
    pub description: Option<String>,
    pub skills: Vec<String>,
    pub agents: Vec<String>,
    pub mcp: Vec<String>,
}

/// Catalogue payload containing all workspace assets, profiles, collisions, and plugin bundles.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueDto {
    pub assets: Vec<CatalogueAssetDto>,
    pub profiles: Vec<CatalogueProfileDto>,
    pub collisions: Vec<Collision>,
    pub plugins: Vec<PluginBundle>,
}

/// Routing and evaluation suite summary payload.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EvalSuiteDto {
    pub tasks: Vec<EvalTask>,
    pub task_problems: Vec<String>,
    pub results: Vec<EvalResultSummary>,
    pub route_cases: Vec<RouteCase>,
    pub route_problems: Vec<String>,
}

/// Transcript usage scan paired with pruning scorecard entries.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UsagePruneDto {
    pub scan: UsageScan,
    pub cards: Vec<PruneCard>,
}

/// Live token cost and collision preview for a draft asset name and description.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AssetBudgetPreviewDto {
    pub tokens: usize,
    pub collisions: Vec<Collision>,
}

/// Parsed external editor executable and argv list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorInvocation {
    pub program: String,
    pub args: Vec<String>,
}

fn map_err(err: impl std::fmt::Display) -> String {
    err.to_string()
}

fn open_configured_workspace(state: &AppState) -> Result<Workspace, String> {
    let path = state.settings().workspace_path;
    Workspace::open(path).map_err(map_err)
}

fn build_provider(
    settings: &AppSettings,
    provider: Option<ProviderKind>,
    api_url: Option<String>,
) -> Box<dyn LlmProvider> {
    let kind = provider.unwrap_or(settings.provider);
    let explicit_url = api_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let settings_url = match kind {
        ProviderKind::Ollama => Some(settings.ollama_url.clone()),
        ProviderKind::OpenAiCompat => settings.api_url.clone(),
    };

    provider::create_provider(kind, explicit_url.or(settings_url), None)
}

pub(crate) fn workspace_is_initialized(path: &Path) -> bool {
    path.is_dir()
        && (path.join("INDEX.md").is_file()
            || path.join("skills").is_dir()
            || path.join("agents").is_dir()
            || path.join("profiles").is_dir())
}

fn workspace_status_for_path(path: &Path) -> WorkspaceStatus {
    let display = path.to_string_lossy().into_owned();
    if workspace_is_initialized(path) {
        WorkspaceStatus::Ready { path: display }
    } else {
        WorkspaceStatus::Uninitialized {
            suggested_path: display,
        }
    }
}

/// Checks whether the configured workspace is initialized and ready.
pub fn get_workspace_status_core(state: &AppState) -> WorkspaceStatus {
    let path = state.settings().workspace_path;
    workspace_status_for_path(&path)
}

/// Initializes a workspace at `path` (optionally with starter assets) and saves it to settings.
pub fn init_workspace_core(
    state: &AppState,
    path: &str,
    use_starter: bool,
) -> Result<WorkspaceStatus, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("workspace path cannot be empty".to_string());
    }
    let target = PathBuf::from(trimmed);
    let (ws, _) = starter::init_workspace_detailed(&target, use_starter).map_err(map_err)?;
    let root = ws.root().to_path_buf();
    state
        .modify_settings(|settings| {
            settings.workspace_path = root.clone();
        })
        .map_err(map_err)?;
    Ok(WorkspaceStatus::Ready {
        path: root.to_string_lossy().into_owned(),
    })
}

/// Switches the active workspace to an existing directory at `path` and persists settings.
pub fn select_workspace_core(state: &AppState, path: &str) -> Result<WorkspaceStatus, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("workspace path cannot be empty".to_string());
    }
    let ws = Workspace::open(PathBuf::from(trimmed)).map_err(map_err)?;
    let root = ws.root().to_path_buf();
    state
        .modify_settings(|settings| {
            settings.workspace_path = root.clone();
        })
        .map_err(map_err)?;
    Ok(workspace_status_for_path(&root))
}

/// Returns the current [`AppSettings`].
pub fn get_settings_core(state: &AppState) -> AppSettings {
    state.settings()
}

/// Validates and persists updated [`AppSettings`].
pub fn save_settings_core(state: &AppState, settings: AppSettings) -> Result<AppSettings, String> {
    state.update_settings(settings).map_err(map_err)
}

/// Computes validation, cross-harness health, context budget, and workspace guide score.
pub fn get_overview_core(state: &AppState) -> Result<OverviewDto, String> {
    let settings = state.settings();
    let ws = Workspace::open(settings.workspace_path).map_err(map_err)?;
    let checks = checks::run(&ws);
    let doctor = doctor::audit(
        &ws,
        &DoctorOptions {
            expected_mcps: vec!["perac".to_string()],
            ..DoctorOptions::default()
        },
    )
    .map_err(map_err)?;

    let all_items = budget::measure(&ws);
    let active = budget::carried(&all_items);
    let total_tokens = budget::total(&active);
    let active_assets = active.len();
    let profile_budgets = budget::by_profile(&ws, &all_items);
    let collisions = budget::collisions(&active, COLLISION_THRESHOLD);
    let audit = audit::scan_workspace(&ws).map_err(map_err)?;
    let guide = guide::diagnose_with_snapshot(
        &ws,
        &GuideOptions {
            budget_limit: settings.budget_limit,
            stale_days: settings.stale_days,
            include_usage: false,
            ..Default::default()
        },
        &checks,
        &doctor,
        &audit,
        &active,
        &collisions,
    );

    Ok(OverviewDto {
        workspace_path: ws.root().to_string_lossy().into_owned(),
        checks,
        doctor,
        total_tokens,
        active_assets,
        profile_budgets,
        collisions,
        guide,
    })
}

/// Lists all catalogued assets, profiles, and description collisions in the workspace.
pub fn list_catalogue_core(state: &AppState) -> Result<CatalogueDto, String> {
    let ws = open_configured_workspace(state)?;
    let table = IndexTable::load(&ws).ok();
    let raw_assets = Catalog::assets(&ws);
    let budget_items = budget::measure_with_assets(&raw_assets, table.as_ref());
    let active = budget::carried(&budget_items);
    let collisions = budget::collisions(&active, COLLISION_THRESHOLD);

    let token_by_path: HashMap<&str, usize> = budget_items
        .iter()
        .map(|item| (item.path.as_str(), item.tokens))
        .collect();

    let assets = raw_assets
        .into_iter()
        .map(|asset| {
            let status = table
                .as_ref()
                .and_then(|t| t.status_for(&asset.path))
                .unwrap_or(Status::Active);
            let harnesses = table
                .as_ref()
                .and_then(|t| t.harnesses_for(&asset.path))
                .unwrap_or_default();
            let tokens = token_by_path.get(asset.path.as_str()).copied().unwrap_or(0);

            CatalogueAssetDto {
                path: asset.path,
                asset_type: asset.asset_type,
                name: asset.name,
                description: asset.description,
                status,
                harnesses,
                tokens,
            }
        })
        .collect();

    let mut profiles = Vec::new();
    for name in Profile::available(&ws) {
        if let Ok(profile) = Profile::load(&ws, &name) {
            profiles.push(CatalogueProfileDto {
                name,
                description: profile.description,
                skills: profile.skills,
                agents: profile.agents,
                mcp: profile.mcp,
            });
        }
    }

    let plugins = plugins::list(&ws);

    Ok(CatalogueDto {
        assets,
        profiles,
        collisions,
        plugins,
    })
}

/// Updates an asset's lifecycle status in `INDEX.md`.
pub fn set_asset_status_core(
    state: &AppState,
    asset_path: &str,
    status: Status,
) -> Result<bool, String> {
    let ws = open_configured_workspace(state)?;
    let confined = ws.confine(asset_path).map_err(map_err)?;
    let normalized_path = ws.rel(&confined);
    let mut table = IndexTable::load(&ws).map_err(map_err)?;
    let changed = table
        .set_status(&normalized_path, status)
        .map_err(map_err)?;
    if changed {
        let _guard = state.begin_mutation();
        table.save(&ws).map_err(map_err)?;
    }
    Ok(changed)
}

/// Adds or removes an asset from a named profile and saves it atomically via `Profile::save`.
pub fn set_profile_membership_core(
    state: &AppState,
    profile_name: &str,
    asset_type: AssetType,
    name: &str,
    included: bool,
) -> Result<(), String> {
    let ws = open_configured_workspace(state)?;
    if asset_type == AssetType::Plugin {
        return Err("plugins cannot be assigned to profiles".to_string());
    }
    if !Catalog::is_valid_name(name) {
        return Err(format!("invalid asset name \"{name}\""));
    }
    if included && !Catalog::exists(&ws, asset_type, name) {
        return Err(format!(
            "cannot add unknown {} \"{name}\" to profile \"{profile_name}\"",
            asset_type.as_str()
        ));
    }

    let mut profile = Profile::load(&ws, profile_name).map_err(map_err)?;
    let all_names = Catalog::names(&ws, asset_type);
    let entries = match asset_type {
        AssetType::Skill => &mut profile.skills,
        AssetType::Agent => &mut profile.agents,
        AssetType::Mcp => &mut profile.mcp,
        AssetType::Plugin => unreachable!(),
    };

    let has_wildcard = entries.iter().any(|item| item == "*");
    if included {
        if !has_wildcard && !entries.iter().any(|item| item == name) {
            entries.push(name.to_string());
        }
    } else if has_wildcard {
        *entries = all_names
            .into_iter()
            .filter(|candidate| candidate != name)
            .collect();
    } else {
        entries.retain(|item| item != name);
    }

    let _guard = state.begin_mutation();
    profile.save(&ws, profile_name).map_err(map_err)?;
    Ok(())
}

/// Validates and copies a skill directory into `skills/<name>` and appends its row to `INDEX.md`.
pub fn import_skill_core(
    state: &AppState,
    source_dir: &str,
    name: Option<&str>,
) -> Result<String, String> {
    let ws = open_configured_workspace(state)?;
    let trimmed_src = source_dir.trim();
    if trimmed_src.is_empty() {
        return Err("source skill directory cannot be empty".to_string());
    }

    let src_path = Path::new(trimmed_src);
    if !src_path.is_dir() {
        return Err(format!(
            "source path \"{}\" is not a directory",
            src_path.display()
        ));
    }

    let src_skill_md = src_path.join("SKILL.md");
    if !src_skill_md.is_file() {
        return Err(format!(
            "source directory \"{}\" does not contain SKILL.md",
            src_path.display()
        ));
    }
    let skill_text = fs::read_to_string(&src_skill_md).map_err(map_err)?;
    let fm = parse_frontmatter(&skill_text)
        .ok_or_else(|| "SKILL.md is missing valid --- frontmatter block".to_string())?;

    let fm_name = fm
        .get("name")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "SKILL.md frontmatter requires a non-empty \"name\"".to_string())?;
    let description = fm
        .get("description")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "SKILL.md frontmatter requires a non-empty \"description\"".to_string())?;

    let skill_name = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fm_name)
        .to_string();

    if !Catalog::is_valid_name(&skill_name) {
        return Err(format!(
            "invalid skill name \"{skill_name}\" — expected ^[a-z0-9][a-z0-9-]*$"
        ));
    }
    if fm_name != skill_name {
        return Err(format!(
            "SKILL.md frontmatter name \"{fm_name}\" must match target skill name \"{skill_name}\""
        ));
    }

    let skill_rel = Catalog::path_of(AssetType::Skill, &skill_name);
    let dest_dir = ws.confine(&skill_rel).map_err(map_err)?;
    if dest_dir.exists() {
        return Err(format!("skill \"{skill_rel}\" already exists in workspace"));
    }

    let mut table = IndexTable::load(&ws).map_err(map_err)?;

    let _guard = state.begin_mutation();
    let src_canon = fs::canonicalize(src_path).map_err(map_err)?;
    let skills_root = ws.confine("skills").map_err(map_err)?;
    fs::create_dir_all(&skills_root).map_err(map_err)?;
    if fs::canonicalize(&skills_root).is_ok_and(|skills_canon| skills_canon.starts_with(&src_canon))
    {
        return Err(
            "source skill directory cannot be an ancestor of workspace skills/".to_string(),
        );
    }

    let mut visited = HashSet::from([src_canon.clone()]);
    if let Err(err) = copy_dir_confined(&src_canon, &src_canon, &dest_dir, &mut visited) {
        let _ = fs::remove_dir_all(&dest_dir);
        return Err(err);
    }

    let harnesses = fm
        .get("harnesses")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("—")
        .to_string();

    let appended = table.append_row(IndexRow {
        asset_type: AssetType::Skill.as_str().to_string(),
        name: skill_name,
        path: skill_rel.clone(),
        description: description.to_string(),
        harnesses,
        status: Status::Active,
    });
    if appended && let Err(err) = table.save(&ws).map_err(map_err) {
        let _ = fs::remove_dir_all(&dest_dir);
        return Err(err);
    }

    Ok(skill_rel)
}

fn copy_dir_confined(
    src_root_canon: &Path,
    src: &Path,
    dest: &Path,
    visited: &mut HashSet<PathBuf>,
) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(map_err)?;
    let entries = fs::read_dir(src).map_err(map_err)?;
    for entry in entries {
        let entry = entry.map_err(map_err)?;
        let file_type = entry.file_type().map_err(map_err)?;
        let src_item = entry.path();
        let dest_item = dest.join(entry.file_name());

        if file_type.is_symlink() {
            let canon = fs::canonicalize(&src_item).map_err(map_err)?;
            if !canon.starts_with(src_root_canon) {
                return Err(format!(
                    "refusing to import symlink \"{}\" pointing outside source directory",
                    src_item.display()
                ));
            }
            if canon.is_dir() {
                copy_subdir_confined(src_root_canon, &src_item, &canon, &dest_item, visited)?;
            } else if canon.is_file() {
                fs::copy(&canon, &dest_item).map_err(map_err)?;
            }
        } else if file_type.is_dir() {
            let canon = fs::canonicalize(&src_item).map_err(map_err)?;
            if !canon.starts_with(src_root_canon) {
                return Err(format!(
                    "refusing to import symlink \"{}\" pointing outside source directory",
                    src_item.display()
                ));
            }
            copy_subdir_confined(src_root_canon, &src_item, &canon, &dest_item, visited)?;
        } else if file_type.is_file() {
            fs::copy(&src_item, &dest_item).map_err(map_err)?;
        }
    }
    Ok(())
}

fn copy_subdir_confined(
    src_root_canon: &Path,
    src_item: &Path,
    canon_dir: &Path,
    dest_item: &Path,
    visited: &mut HashSet<PathBuf>,
) -> Result<(), String> {
    if !visited.insert(canon_dir.to_path_buf()) {
        return Err(format!(
            "cyclic symlink detected at \"{}\"",
            src_item.display()
        ));
    }
    let res = copy_dir_confined(src_root_canon, canon_dir, dest_item, visited);
    visited.remove(canon_dir);
    res
}

/// Resolves and confines a workspace-relative path for external editor opening.
pub fn resolve_editor_path_core(state: &AppState, rel_path: &str) -> Result<PathBuf, String> {
    let ws = open_configured_workspace(state)?;
    let confined = ws.confine(rel_path).map_err(map_err)?;
    if confined.is_dir() {
        let norm_rel = ws.rel(&confined);
        let parts: Vec<&str> = norm_rel.split('/').filter(|s| !s.is_empty()).collect();
        let candidates: &[&str] = match parts.as_slice() {
            ["skills", _] => &["SKILL.md"],
            ["plugins", _] => &["plugin.json"],
            ["mcp", _] => &["mcp.json", "package.json", "Cargo.toml"],
            _ => &[
                "SKILL.md",
                "plugin.json",
                "mcp.json",
                "package.json",
                "Cargo.toml",
            ],
        };
        for entry in candidates {
            let entry_rel = format!("{norm_rel}/{entry}");
            if let Ok(entry_path) = ws.confine(&entry_rel)
                && entry_path.is_file()
            {
                return Ok(entry_path);
            }
        }
    }
    if !confined.exists() {
        return Err(format!("path \"{rel_path}\" does not exist in workspace"));
    }
    Ok(confined)
}

/// Splits `$EDITOR` safely into executable + flags and appends `confined_path` as a single argv item.
pub fn build_editor_invocation(
    editor_env: Option<&str>,
    confined_path: &Path,
) -> Option<EditorInvocation> {
    let raw = editor_env.map(str::trim).filter(|s| !s.is_empty())?;
    let tokens = split_command_tokens(raw);
    let mut iter = tokens.into_iter();
    let program = iter.next().filter(|p| !p.trim().is_empty())?;
    let mut args: Vec<String> = iter.collect();
    args.push(confined_path.to_string_lossy().into_owned());
    Some(EditorInvocation { program, args })
}

fn split_command_tokens(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut in_token = false;
    let mut chars = raw.chars().peekable();

    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == '\\' && q == '"' && chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else if ch == q {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            None => {
                if ch.is_whitespace() {
                    if in_token {
                        tokens.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                } else if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                    in_token = true;
                } else {
                    current.push(ch);
                    in_token = true;
                }
            }
        }
    }

    if in_token {
        tokens.push(current);
    }
    tokens
}

/// Plans or applies harness sync via `perac-core`, acquiring [`AppState::begin_mutation`] when applying.
pub fn sync_harnesses_core(
    state: &AppState,
    target: Option<HarnessKind>,
    profile: Option<String>,
    apply: bool,
) -> Result<SyncReport, String> {
    sync_harnesses_with_bases(state, target, profile, apply, BTreeMap::new())
}

/// Testable harness sync entry point allowing isolated `base_overrides`.
pub fn sync_harnesses_with_bases(
    state: &AppState,
    target: Option<HarnessKind>,
    profile: Option<String>,
    apply: bool,
    base_overrides: BTreeMap<HarnessKind, PathBuf>,
) -> Result<SyncReport, String> {
    let ws = open_configured_workspace(state)?;
    let _guard = if apply {
        Some(state.begin_mutation())
    } else {
        None
    };

    sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: target.into_iter().collect(),
            base_overrides,
            profile,
            plugin: None,
            mcp_servers: Vec::new(),
            force: false,
            apply,
            ..Default::default()
        },
    )
    .map_err(map_err)
}

/// Audits or repairs harness links via `perac-core`, acquiring [`AppState::begin_mutation`] when applying.
pub fn repair_harnesses_core(
    state: &AppState,
    target: Option<HarnessKind>,
    apply: bool,
) -> Result<DoctorReport, String> {
    repair_harnesses_with_bases(state, target, apply, BTreeMap::new())
}

/// Testable harness audit/repair entry point allowing isolated `base_overrides`.
pub fn repair_harnesses_with_bases(
    state: &AppState,
    target: Option<HarnessKind>,
    apply: bool,
    base_overrides: BTreeMap<HarnessKind, PathBuf>,
) -> Result<DoctorReport, String> {
    let ws = open_configured_workspace(state)?;
    let _guard = if apply {
        Some(state.begin_mutation())
    } else {
        None
    };

    doctor::audit(
        &ws,
        &DoctorOptions {
            targets: target.into_iter().collect(),
            base_overrides,
            expected_mcps: vec!["perac".to_string()],
            fix: true,
            apply,
        },
    )
    .map_err(map_err)
}

/// Lists pulled models from the configured Ollama server.
pub fn list_ollama_models_core(state: &AppState) -> Result<Vec<String>, String> {
    let ollama_url = state.settings().ollama_url;
    let provider = OllamaProvider::new(Some(ollama_url));
    provider.list_models().map_err(map_err)
}

/// Lists available models from the requested or configured LLM provider backend.
pub fn list_provider_models_core(
    state: &AppState,
    provider: Option<ProviderKind>,
    api_url: Option<String>,
) -> Result<Vec<String>, String> {
    let settings = state.settings();
    let llm = build_provider(&settings, provider, api_url);
    llm.list_models().map_err(map_err)
}

/// Loads eval tasks, recorded result summaries, and routing cases from the workspace.
pub fn list_eval_suite_core(state: &AppState) -> Result<EvalSuiteDto, String> {
    let ws = open_configured_workspace(state)?;
    let task_set = evals::load_tasks(&ws);
    let results = evals::list_results(&ws);
    let route_suite = route::load_cases(&ws);
    Ok(EvalSuiteDto {
        tasks: task_set.tasks,
        task_problems: task_set.problems,
        results,
        route_cases: route_suite.cases,
        route_problems: route_suite.problems,
    })
}

/// Runs either the offline lexical router (`model == None`) or configured provider model router (`model == Some`).
pub fn run_route_core(
    state: &AppState,
    model: Option<String>,
    timeout_secs: u64,
) -> Result<RouteReport, String> {
    run_route_with_provider_core(state, model, timeout_secs, None, None)
}

/// Runs either the offline lexical router or an explicit/configured LLM provider model router.
pub fn run_route_with_provider_core(
    state: &AppState,
    model: Option<String>,
    timeout_secs: u64,
    provider: Option<ProviderKind>,
    api_url: Option<String>,
) -> Result<RouteReport, String> {
    if timeout_secs == 0 {
        return Err("timeoutSecs must be greater than 0".to_string());
    }
    let ws = open_configured_workspace(state)?;
    let suite = route::load_cases(&ws);
    if !suite.problems.is_empty() {
        return Err(suite.problems.join("\n"));
    }

    let trimmed_model = model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    match trimmed_model {
        Some(model_name) => {
            let settings = state.settings();
            let llm = build_provider(&settings, provider, api_url);
            route::run_model(&ws, &suite, llm.as_ref(), &model_name, timeout_secs).map_err(map_err)
        }
        None => Ok(route::run_lexical(&ws, &suite)),
    }
}

/// Runs baseline and with-asset generations and grades them with the configured LLM-as-judge provider.
pub fn run_eval_core(
    state: &AppState,
    task_name: &str,
    model: &str,
    judge: Option<String>,
    timeout_secs: u64,
) -> Result<EvalRunResult, String> {
    run_eval_with_provider_core(state, task_name, model, judge, timeout_secs, None, None)
}

/// Runs baseline and with-asset generations and grades them with an explicit or configured LLM-as-judge provider.
pub fn run_eval_with_provider_core(
    state: &AppState,
    task_name: &str,
    model: &str,
    judge: Option<String>,
    timeout_secs: u64,
    provider: Option<ProviderKind>,
    api_url: Option<String>,
) -> Result<EvalRunResult, String> {
    if timeout_secs == 0 {
        return Err("timeoutSecs must be greater than 0".to_string());
    }
    if model.trim().is_empty() {
        return Err("model cannot be empty".to_string());
    }
    let settings = state.settings();
    let ws = Workspace::open(settings.workspace_path.clone()).map_err(map_err)?;
    let llm = build_provider(&settings, provider, api_url);
    evals::run_and_judge(
        &ws,
        task_name,
        llm.as_ref(),
        &EvalRunOptions {
            model: model.to_string(),
            judge_model: judge,
            timeout_secs,
            date_override: None,
        },
    )
    .map_err(map_err)
}

/// Applies a human verdict override onto an existing eval result file under `evals/results/`.
pub fn override_eval_verdict_core(
    state: &AppState,
    result_file: &str,
    verdict: EvalVerdict,
    note: Option<&str>,
) -> Result<String, String> {
    let ws = open_configured_workspace(state)?;
    let resolved_rel = if !result_file.contains('/')
        && !result_file.contains('\\')
        && ws
            .confine(&format!("evals/results/{result_file}"))
            .is_ok_and(|p| p.is_file())
    {
        format!("evals/results/{result_file}")
    } else {
        result_file.to_string()
    };

    let updated_abs =
        evals::override_verdict(&ws, &resolved_rel, verdict, note).map_err(map_err)?;
    Ok(ws.rel(&updated_abs))
}

/// Scans transcript usage and computes pruning scorecards.
pub fn get_usage_and_prune_core(
    state: &AppState,
    days: u64,
    stale_days: u64,
) -> Result<UsagePruneDto, String> {
    get_usage_and_prune_with_roots(state, days, stale_days, BTreeMap::new())
}

/// Testable usage & prune scorecard helper allowing explicit transcript `roots`.
pub fn get_usage_and_prune_with_roots(
    state: &AppState,
    days: u64,
    stale_days: u64,
    roots: BTreeMap<HarnessKind, PathBuf>,
) -> Result<UsagePruneDto, String> {
    let ws = open_configured_workspace(state)?;
    let scan = usage::scan(
        &ws,
        &UsageOptions {
            days,
            source: UsageSource::All,
            roots,
            now_ms: None,
        },
    );
    let cards = prune::scorecard(&ws, &scan, stale_days, None);
    Ok(UsagePruneDto { scan, cards })
}

/// Applies deprecate pruning verdicts to `INDEX.md`, preserving `perac-core`'s zero-transcript guard.
pub fn apply_prune_core(
    state: &AppState,
    days: u64,
    stale_days: u64,
) -> Result<Vec<String>, String> {
    apply_prune_with_roots(state, days, stale_days, BTreeMap::new())
}

/// Testable prune apply helper allowing explicit transcript `roots`.
pub fn apply_prune_with_roots(
    state: &AppState,
    days: u64,
    stale_days: u64,
    roots: BTreeMap<HarnessKind, PathBuf>,
) -> Result<Vec<String>, String> {
    let ws = open_configured_workspace(state)?;
    let scan = usage::scan(
        &ws,
        &UsageOptions {
            days,
            source: UsageSource::All,
            roots,
            now_ms: None,
        },
    );
    let cards = prune::scorecard(&ws, &scan, stale_days, None);
    let _guard = state.begin_mutation();
    prune::apply_checked(&ws, &scan, &cards).map_err(map_err)
}

/// Computes the 6-pillar Workspace Health Score and prioritized action plan.
pub fn get_guide_core(state: &AppState, include_usage: bool) -> Result<GuideReport, String> {
    let settings = state.settings();
    let ws = Workspace::open(settings.workspace_path).map_err(map_err)?;
    guide::diagnose(
        &ws,
        &GuideOptions {
            budget_limit: settings.budget_limit,
            stale_days: settings.stale_days,
            include_usage,
            ..Default::default()
        },
    )
    .map_err(map_err)
}

/// Recommends matching active assets, plugin bundles, and workflow steps for a task prompt.
pub fn recommend_for_task_core(
    state: &AppState,
    task: &str,
    limit: Option<usize>,
) -> Result<TaskGuidance, String> {
    let trimmed = task.trim();
    if trimmed.is_empty() {
        return Err("task cannot be empty".to_string());
    }
    let effective_limit = limit.unwrap_or(5);
    if effective_limit == 0 {
        return Err("limit must be greater than 0".to_string());
    }
    let ws = open_configured_workspace(state)?;
    Ok(guide::recommend_for_task(&ws, trimmed, effective_limit))
}

/// Generates verified self-evolution proposals (offline or via an LLM provider).
pub fn propose_evolution_core(
    state: &AppState,
    model: Option<String>,
    provider: Option<ProviderKind>,
    api_url: Option<String>,
    timeout_secs: Option<u64>,
    max_proposals: Option<usize>,
) -> Result<EvolutionPlan, String> {
    if timeout_secs == Some(0) {
        return Err("timeoutSecs must be greater than 0".to_string());
    }
    if max_proposals == Some(0) {
        return Err("maxProposals must be greater than 0".to_string());
    }
    let settings = state.settings();
    let ws = Workspace::open(settings.workspace_path.clone()).map_err(map_err)?;
    let trimmed_model = model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let llm = trimmed_model
        .as_ref()
        .map(|_| build_provider(&settings, provider, api_url));

    evolve::propose(
        &ws,
        &ProposeOptions {
            model: trimmed_model,
            timeout_secs: timeout_secs.unwrap_or(120),
            collision_threshold: COLLISION_THRESHOLD,
            max_proposals: max_proposals.unwrap_or(10),
        },
        llm.as_deref(),
    )
    .map_err(map_err)
}

/// Plans or applies selected self-evolution proposals with atomic pre-mutation snapshots.
pub fn apply_evolution_core(
    state: &AppState,
    proposals: &[EvolutionProposal],
    apply: bool,
) -> Result<EvolutionApplyReport, String> {
    let ws = open_configured_workspace(state)?;
    let _guard = if apply {
        Some(state.begin_mutation())
    } else {
        None
    };
    evolve::apply(&ws, proposals, apply).map_err(map_err)
}

/// Lists all recorded self-evolution audit snapshots newest-first.
pub fn list_evolution_history_core(state: &AppState) -> Result<Vec<EvolutionRecord>, String> {
    let ws = open_configured_workspace(state)?;
    evolve::history(&ws).map_err(map_err)
}

/// Plans or executes rollback of an applied evolution snapshot by ID.
pub fn rollback_evolution_core(
    state: &AppState,
    id: &str,
    apply: bool,
) -> Result<RollbackReport, String> {
    let ws = open_configured_workspace(state)?;
    let _guard = if apply {
        Some(state.begin_mutation())
    } else {
        None
    };
    evolve::rollback(&ws, id, apply).map_err(map_err)
}

/// Mines harness transcripts for recurring user prompt clusters uncovered by active assets.
pub fn mine_prompt_gaps_core(
    state: &AppState,
    days: Option<u64>,
    min_count: Option<usize>,
    max_gaps: Option<usize>,
) -> Result<GapReport, String> {
    mine_prompt_gaps_with_roots(state, days, min_count, max_gaps, BTreeMap::new())
}

/// Testable transcript gap-mining helper allowing explicit transcript `roots`.
pub fn mine_prompt_gaps_with_roots(
    state: &AppState,
    days: Option<u64>,
    min_count: Option<usize>,
    max_gaps: Option<usize>,
    roots: BTreeMap<HarnessKind, PathBuf>,
) -> Result<GapReport, String> {
    let effective_min_count = min_count.unwrap_or(3);
    if effective_min_count == 0 {
        return Err("minCount must be greater than 0".to_string());
    }
    let effective_max_gaps = max_gaps.unwrap_or(10);
    if effective_max_gaps == 0 {
        return Err("maxGaps must be greater than 0".to_string());
    }
    let ws = open_configured_workspace(state)?;
    Ok(evolve::mine_gaps(
        &ws,
        &GapMineOptions {
            source: UsageSource::All,
            roots,
            min_count: effective_min_count,
            max_gaps: effective_max_gaps,
            days: days.unwrap_or(90),
        },
    ))
}

/// Plans or applies harness sync scoped to a single plugin bundle.
pub fn sync_plugin_core(
    state: &AppState,
    plugin: &str,
    target: Option<HarnessKind>,
    apply: bool,
) -> Result<SyncReport, String> {
    sync_plugin_with_bases(state, plugin, target, apply, BTreeMap::new())
}

/// Testable plugin sync entry point allowing isolated `base_overrides`.
pub fn sync_plugin_with_bases(
    state: &AppState,
    plugin: &str,
    target: Option<HarnessKind>,
    apply: bool,
    base_overrides: BTreeMap<HarnessKind, PathBuf>,
) -> Result<SyncReport, String> {
    let trimmed = plugin.trim();
    if trimmed.is_empty() {
        return Err("plugin name cannot be empty".to_string());
    }
    let ws = open_configured_workspace(state)?;
    let _guard = if apply {
        Some(state.begin_mutation())
    } else {
        None
    };

    sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: target.into_iter().collect(),
            base_overrides,
            profile: None,
            plugin: Some(trimmed.to_string()),
            mcp_servers: Vec::new(),
            force: false,
            apply,
            ..Default::default()
        },
    )
    .map_err(map_err)
}

/// Scaffolds a check-clean skill, agent, or plugin bundle and updates `INDEX.md`.
pub fn create_asset_core(
    state: &AppState,
    asset_type: AssetType,
    name: &str,
    description: &str,
    harnesses: Vec<String>,
    with_eval: bool,
) -> Result<ScaffoldResult, String> {
    let ws = open_configured_workspace(state)?;
    let _guard = state.begin_mutation();
    scaffold::create_asset(
        &ws,
        &ScaffoldOptions {
            asset_type,
            name: name.to_string(),
            description: description.to_string(),
            harnesses,
            with_eval,
        },
    )
    .map_err(map_err)
}

/// Estimates standing token cost and description collisions against existing carried assets.
pub fn preview_asset_budget_core(
    state: &AppState,
    name: &str,
    description: &str,
) -> Result<AssetBudgetPreviewDto, String> {
    const PREVIEW_SENTINEL: &str = "\0__perac_preview__";
    let ws = open_configured_workspace(state)?;
    let trimmed_name = name.trim();
    let normalized_desc: String = description.split_whitespace().collect::<Vec<_>>().join(" ");

    let tokens = if trimmed_name.is_empty() && normalized_desc.is_empty() {
        0
    } else if trimmed_name.is_empty() {
        text::estimate_tokens(&normalized_desc)
    } else {
        text::estimate_tokens(&format!("{trimmed_name}: {normalized_desc}"))
    };

    let existing = budget::carried(&budget::measure(&ws));
    let mut items = Vec::with_capacity(existing.len() + 1);
    items.push(BudgetItem {
        path: PREVIEW_SENTINEL.to_string(),
        asset_type: AssetType::Skill,
        name: trimmed_name.to_string(),
        tokens,
        status: Status::Active,
        description: normalized_desc,
    });
    items.extend(existing);

    let display_label = if trimmed_name.is_empty() {
        "draft".to_string()
    } else {
        trimmed_name.to_string()
    };
    let collisions = budget::collisions(&items, COLLISION_THRESHOLD)
        .into_iter()
        .filter(|c| c.a == PREVIEW_SENTINEL)
        .map(|mut c| {
            c.a = display_label.clone();
            c
        })
        .collect();

    Ok(AssetBudgetPreviewDto { tokens, collisions })
}

async fn run_blocking<T, F>(task: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|err| format!("background task failed: {err}"))?
}

#[tauri::command]
pub fn get_workspace_status(state: tauri::State<'_, AppState>) -> WorkspaceStatus {
    get_workspace_status_core(&state)
}

#[tauri::command]
pub async fn init_workspace(
    state: tauri::State<'_, AppState>,
    path: String,
    use_starter: bool,
) -> Result<WorkspaceStatus, String> {
    let owned = state.inner().clone();
    run_blocking(move || init_workspace_core(&owned, &path, use_starter)).await
}

#[tauri::command]
pub async fn select_workspace(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<WorkspaceStatus, String> {
    let owned = state.inner().clone();
    run_blocking(move || select_workspace_core(&owned, &path)).await
}

#[tauri::command]
pub fn get_settings(state: tauri::State<'_, AppState>) -> AppSettings {
    get_settings_core(&state)
}

#[tauri::command]
pub async fn save_settings(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let owned = state.inner().clone();
    let refresh_state = owned.clone();
    let saved = run_blocking(move || save_settings_core(&owned, settings)).await?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::watcher::refresh_now(&app, &refresh_state);
    });
    Ok(saved)
}

#[tauri::command]
pub async fn get_overview(state: tauri::State<'_, AppState>) -> Result<OverviewDto, String> {
    let owned = state.inner().clone();
    run_blocking(move || get_overview_core(&owned)).await
}

#[tauri::command]
pub async fn list_catalogue(state: tauri::State<'_, AppState>) -> Result<CatalogueDto, String> {
    let owned = state.inner().clone();
    run_blocking(move || list_catalogue_core(&owned)).await
}

#[tauri::command]
pub async fn set_asset_status(
    state: tauri::State<'_, AppState>,
    asset_path: String,
    status: Status,
) -> Result<bool, String> {
    let owned = state.inner().clone();
    run_blocking(move || set_asset_status_core(&owned, &asset_path, status)).await
}

#[tauri::command]
pub async fn set_profile_membership(
    state: tauri::State<'_, AppState>,
    profile: String,
    asset_type: AssetType,
    name: String,
    included: bool,
) -> Result<(), String> {
    let owned = state.inner().clone();
    run_blocking(move || set_profile_membership_core(&owned, &profile, asset_type, &name, included))
        .await
}

#[tauri::command]
pub async fn import_skill(
    state: tauri::State<'_, AppState>,
    source_dir: String,
    name: Option<String>,
) -> Result<String, String> {
    let owned = state.inner().clone();
    run_blocking(move || import_skill_core(&owned, &source_dir, name.as_deref())).await
}

#[tauri::command]
pub async fn open_in_editor(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    rel_path: String,
) -> Result<(), String> {
    let owned = state.inner().clone();
    let confined = run_blocking(move || resolve_editor_path_core(&owned, &rel_path)).await?;
    let editor_env = std::env::var("EDITOR").ok();
    if let Some(inv) = build_editor_invocation(editor_env.as_deref(), &confined) {
        run_blocking(move || {
            Command::new(&inv.program)
                .args(&inv.args)
                .spawn()
                .map(|_| ())
                .map_err(|err| format!("failed to launch editor \"{}\": {err}", inv.program))
        })
        .await
    } else {
        let path_str = confined.to_string_lossy().into_owned();
        app.opener()
            .open_path(path_str, None::<&str>)
            .map_err(|err| format!("failed to open file in default editor: {err}"))
    }
}

#[tauri::command]
pub async fn sync_harnesses(
    state: tauri::State<'_, AppState>,
    target: Option<HarnessKind>,
    profile: Option<String>,
    apply: bool,
) -> Result<SyncReport, String> {
    let owned = state.inner().clone();
    run_blocking(move || sync_harnesses_core(&owned, target, profile, apply)).await
}

#[tauri::command]
pub async fn repair_harnesses(
    state: tauri::State<'_, AppState>,
    target: Option<HarnessKind>,
    apply: bool,
) -> Result<DoctorReport, String> {
    let owned = state.inner().clone();
    run_blocking(move || repair_harnesses_core(&owned, target, apply)).await
}

#[tauri::command]
pub async fn list_ollama_models(state: tauri::State<'_, AppState>) -> Result<Vec<String>, String> {
    let owned = state.inner().clone();
    run_blocking(move || list_ollama_models_core(&owned)).await
}

#[tauri::command]
pub async fn list_eval_suite(state: tauri::State<'_, AppState>) -> Result<EvalSuiteDto, String> {
    let owned = state.inner().clone();
    run_blocking(move || list_eval_suite_core(&owned)).await
}

#[tauri::command]
pub async fn run_route(
    state: tauri::State<'_, AppState>,
    model: Option<String>,
    timeout_secs: u64,
    provider: Option<ProviderKind>,
    api_url: Option<String>,
) -> Result<RouteReport, String> {
    let owned = state.inner().clone();
    run_blocking(move || {
        run_route_with_provider_core(&owned, model, timeout_secs, provider, api_url)
    })
    .await
}

#[tauri::command]
pub async fn run_eval(
    state: tauri::State<'_, AppState>,
    task_name: String,
    model: String,
    judge: Option<String>,
    timeout_secs: u64,
    provider: Option<ProviderKind>,
    api_url: Option<String>,
) -> Result<EvalRunResult, String> {
    let owned = state.inner().clone();
    run_blocking(move || {
        run_eval_with_provider_core(
            &owned,
            &task_name,
            &model,
            judge,
            timeout_secs,
            provider,
            api_url,
        )
    })
    .await
}

#[tauri::command]
pub async fn override_eval_verdict(
    state: tauri::State<'_, AppState>,
    result_file: String,
    verdict: EvalVerdict,
    note: Option<String>,
) -> Result<String, String> {
    let owned = state.inner().clone();
    run_blocking(move || override_eval_verdict_core(&owned, &result_file, verdict, note.as_deref()))
        .await
}

#[tauri::command]
pub async fn get_usage_and_prune(
    state: tauri::State<'_, AppState>,
    days: u64,
    stale_days: u64,
) -> Result<UsagePruneDto, String> {
    let owned = state.inner().clone();
    run_blocking(move || get_usage_and_prune_core(&owned, days, stale_days)).await
}

#[tauri::command]
pub async fn apply_prune(
    state: tauri::State<'_, AppState>,
    days: u64,
    stale_days: u64,
) -> Result<Vec<String>, String> {
    let owned = state.inner().clone();
    run_blocking(move || apply_prune_core(&owned, days, stale_days)).await
}

#[tauri::command]
pub async fn get_guide(
    state: tauri::State<'_, AppState>,
    include_usage: Option<bool>,
) -> Result<GuideReport, String> {
    let owned = state.inner().clone();
    run_blocking(move || get_guide_core(&owned, include_usage.unwrap_or(false))).await
}

#[tauri::command]
pub async fn recommend_for_task(
    state: tauri::State<'_, AppState>,
    task: String,
    limit: Option<usize>,
) -> Result<TaskGuidance, String> {
    let owned = state.inner().clone();
    run_blocking(move || recommend_for_task_core(&owned, &task, limit)).await
}

#[tauri::command]
pub async fn propose_evolution(
    state: tauri::State<'_, AppState>,
    model: Option<String>,
    provider: Option<ProviderKind>,
    api_url: Option<String>,
    timeout_secs: Option<u64>,
    max_proposals: Option<usize>,
) -> Result<EvolutionPlan, String> {
    let owned = state.inner().clone();
    run_blocking(move || {
        propose_evolution_core(
            &owned,
            model,
            provider,
            api_url,
            timeout_secs,
            max_proposals,
        )
    })
    .await
}

#[tauri::command]
pub async fn apply_evolution(
    state: tauri::State<'_, AppState>,
    proposals: Vec<EvolutionProposal>,
    apply: bool,
) -> Result<EvolutionApplyReport, String> {
    let owned = state.inner().clone();
    run_blocking(move || apply_evolution_core(&owned, &proposals, apply)).await
}

#[tauri::command]
pub async fn list_evolution_history(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<EvolutionRecord>, String> {
    let owned = state.inner().clone();
    run_blocking(move || list_evolution_history_core(&owned)).await
}

#[tauri::command]
pub async fn rollback_evolution(
    state: tauri::State<'_, AppState>,
    id: String,
    apply: bool,
) -> Result<RollbackReport, String> {
    let owned = state.inner().clone();
    run_blocking(move || rollback_evolution_core(&owned, &id, apply)).await
}

#[tauri::command]
pub async fn mine_prompt_gaps(
    state: tauri::State<'_, AppState>,
    days: Option<u64>,
    min_count: Option<usize>,
    max_gaps: Option<usize>,
) -> Result<GapReport, String> {
    let owned = state.inner().clone();
    run_blocking(move || mine_prompt_gaps_core(&owned, days, min_count, max_gaps)).await
}

#[tauri::command]
pub async fn sync_plugin(
    state: tauri::State<'_, AppState>,
    plugin: String,
    target: Option<HarnessKind>,
    apply: bool,
) -> Result<SyncReport, String> {
    let owned = state.inner().clone();
    run_blocking(move || sync_plugin_core(&owned, &plugin, target, apply)).await
}

#[tauri::command]
pub async fn create_asset(
    state: tauri::State<'_, AppState>,
    asset_type: AssetType,
    name: String,
    description: String,
    harnesses: Vec<String>,
    with_eval: bool,
) -> Result<ScaffoldResult, String> {
    let owned = state.inner().clone();
    run_blocking(move || {
        create_asset_core(
            &owned,
            asset_type,
            &name,
            &description,
            harnesses,
            with_eval,
        )
    })
    .await
}

#[tauri::command]
pub async fn preview_asset_budget(
    state: tauri::State<'_, AppState>,
    name: String,
    description: String,
) -> Result<AssetBudgetPreviewDto, String> {
    let owned = state.inner().clone();
    run_blocking(move || preview_asset_budget_core(&owned, &name, &description)).await
}

#[tauri::command]
pub async fn list_provider_models(
    state: tauri::State<'_, AppState>,
    provider: Option<ProviderKind>,
    api_url: Option<String>,
) -> Result<Vec<String>, String> {
    let owned = state.inner().clone();
    run_blocking(move || list_provider_models_core(&owned, provider, api_url)).await
}
