use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use perac_core::budget::{self, Collision, ProfileBudget};
use perac_core::checks::{self, CheckReport};
use perac_core::doctor::{self, DoctorOptions, DoctorReport};
use perac_core::evals::{
    self, EvalResultSummary, EvalRunOptions, EvalRunResult, EvalTask, EvalVerdict,
};
use perac_core::harness::HarnessKind;
use perac_core::provider::{LlmProvider, OllamaProvider};
use perac_core::prune::{self, PruneCard};
use perac_core::route::{self, RouteCase, RouteReport};
use perac_core::starter;
use perac_core::sync::{self, SyncOptions, SyncReport};
use perac_core::usage::{self, UsageOptions, UsageScan, UsageSource};
use perac_core::{
    AssetType, Catalog, IndexRow, IndexTable, Profile, Status, Workspace, parse_frontmatter,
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

/// Overview dashboard payload aggregating check findings, harness health, and token budgets.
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

/// Catalogue payload containing all workspace assets, profiles, and description collisions.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueDto {
    pub assets: Vec<CatalogueAssetDto>,
    pub profiles: Vec<CatalogueProfileDto>,
    pub collisions: Vec<Collision>,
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

/// Computes validation, cross-harness health, and context budget summary for the workspace.
pub fn get_overview_core(state: &AppState) -> Result<OverviewDto, String> {
    let ws = open_configured_workspace(state)?;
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

    Ok(OverviewDto {
        workspace_path: ws.root().to_string_lossy().into_owned(),
        checks,
        doctor,
        total_tokens,
        active_assets,
        profile_budgets,
        collisions,
    })
}

/// Lists all catalogued assets, profiles, and description collisions in the workspace.
pub fn list_catalogue_core(state: &AppState) -> Result<CatalogueDto, String> {
    let ws = open_configured_workspace(state)?;
    let table = IndexTable::load(&ws).ok();
    let budget_items = budget::measure(&ws);
    let active = budget::carried(&budget_items);
    let collisions = budget::collisions(&active, COLLISION_THRESHOLD);

    let token_by_path: HashMap<&str, usize> = budget_items
        .iter()
        .map(|item| (item.path.as_str(), item.tokens))
        .collect();

    let assets = Catalog::assets(&ws)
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

    Ok(CatalogueDto {
        assets,
        profiles,
        collisions,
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
        let skill_rel = format!("{}/SKILL.md", rel_path.trim_end_matches(['/', '\\']));
        if let Ok(skill_md) = ws.confine(&skill_rel)
            && skill_md.is_file()
        {
            return Ok(skill_md);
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
    let program = iter.next()?;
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

/// Runs either the offline lexical router (`model == None`) or Ollama model router (`model == Some`).
pub fn run_route_core(
    state: &AppState,
    model: Option<String>,
    timeout_secs: u64,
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
            let provider = OllamaProvider::new(Some(state.settings().ollama_url));
            route::run_model(&ws, &suite, &provider, &model_name, timeout_secs).map_err(map_err)
        }
        None => Ok(route::run_lexical(&ws, &suite)),
    }
}

/// Runs baseline and with-asset generations and grades them with Ollama LLM-as-judge.
pub fn run_eval_core(
    state: &AppState,
    task_name: &str,
    model: &str,
    judge: Option<String>,
    timeout_secs: u64,
) -> Result<EvalRunResult, String> {
    if timeout_secs == 0 {
        return Err("timeoutSecs must be greater than 0".to_string());
    }
    if model.trim().is_empty() {
        return Err("model cannot be empty".to_string());
    }
    let ws = open_configured_workspace(state)?;
    let provider = OllamaProvider::new(Some(state.settings().ollama_url));
    evals::run_and_judge(
        &ws,
        task_name,
        &provider,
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
    prune::apply_checked(&ws, &scan, &cards).map_err(map_err)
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
    state: tauri::State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let owned = state.inner().clone();
    run_blocking(move || save_settings_core(&owned, settings)).await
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
) -> Result<RouteReport, String> {
    let owned = state.inner().clone();
    run_blocking(move || run_route_core(&owned, model, timeout_secs)).await
}

#[tauri::command]
pub async fn run_eval(
    state: tauri::State<'_, AppState>,
    task_name: String,
    model: String,
    judge: Option<String>,
    timeout_secs: u64,
) -> Result<EvalRunResult, String> {
    let owned = state.inner().clone();
    run_blocking(move || run_eval_core(&owned, &task_name, &model, judge, timeout_secs)).await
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
