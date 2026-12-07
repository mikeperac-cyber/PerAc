use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::harness::{self, HarnessKind, HarnessScope};
use crate::link_state::{backup_path, is_link_or_junction, normalize_link_target};
use crate::sync::{
    self, SyncMode, SyncOptions, SyncReport, filter_active_assets, load_optional_index,
};
use crate::{
    AssetType, Catalog, IndexTable, PeracError, Profile, Status, Workspace, budget, plugins, text,
};

const MANIFEST_FILE: &str = "perac.toml";
const MANIFEST_VERSION: u32 = 1;

/// Repository-local PerAc overlay manifest stored in `<project_dir>/perac.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugins: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub harnesses: Vec<HarnessKind>,
    #[serde(default)]
    pub sync_mode: SyncMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_max: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guardrails: Option<String>,
}

/// Detected technology stacks in a repository and matching workspace recommendations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackDetection {
    pub detected_stacks: Vec<String>,
    pub recommended_profile: Option<String>,
    pub recommended_plugins: Vec<String>,
    pub recommended_skills: Vec<String>,
}

/// Summary of planning or applying a project-scoped overlay sync from `perac.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSyncReport {
    pub project_dir: String,
    pub sync_mode: SyncMode,
    pub full_tokens: usize,
    pub carried_tokens: usize,
    pub budget_ok: bool,
    pub sync: SyncReport,
}

/// Inspects repository marker files in `project_dir` and recommends matching profiles, plugins,
/// and active skills present in `ws`.
pub fn detect_stack(project_dir: &Path, ws: &Workspace) -> StackDetection {
    let mut detected_stacks = Vec::new();
    if project_dir.join("Cargo.toml").is_file() {
        detected_stacks.push("rust".to_string());
    }
    if project_dir.join("package.json").is_file() || project_dir.join("tsconfig.json").is_file() {
        detected_stacks.push("typescript-node".to_string());
    }
    if project_dir.join("pyproject.toml").is_file()
        || project_dir.join("requirements.txt").is_file()
    {
        detected_stacks.push("python".to_string());
    }
    if project_dir.join("go.mod").is_file() {
        detected_stacks.push("go".to_string());
    }
    if project_dir.join("Dockerfile").is_file()
        || project_dir.join("compose.yml").is_file()
        || project_dir.join("docker-compose.yml").is_file()
    {
        detected_stacks.push("docker".to_string());
    }
    if project_dir.join(".github").join("workflows").is_dir() {
        detected_stacks.push("github-actions".to_string());
    }

    if detected_stacks.is_empty() {
        return StackDetection {
            detected_stacks,
            recommended_profile: None,
            recommended_plugins: Vec::new(),
            recommended_skills: Vec::new(),
        };
    }

    let available_profiles = Profile::available(ws);
    let has_profile = |name: &str| available_profiles.iter().any(|p| p == name);
    let has_only_web = detected_stacks
        .iter()
        .all(|s| matches!(s.as_str(), "typescript-node" | "docker" | "github-actions"))
        && detected_stacks.iter().any(|s| s == "typescript-node");

    let recommended_profile = if has_only_web && has_profile("web") {
        Some("web".to_string())
    } else if has_profile("build") {
        Some("build".to_string())
    } else if has_profile("core-minimal") {
        Some("core-minimal".to_string())
    } else {
        available_profiles
            .iter()
            .find(|p| p.as_str() != "all")
            .or_else(|| available_profiles.first())
            .cloned()
    };

    let stack_tokens: BTreeSet<String> = detected_stacks
        .iter()
        .flat_map(|s| text::token_set(s))
        .collect();

    let mut plugin_candidates = Vec::new();
    let has_code_stack = detected_stacks
        .iter()
        .any(|s| matches!(s.as_str(), "rust" | "typescript-node" | "python" | "go"));
    let has_ops_stack = detected_stacks
        .iter()
        .any(|s| matches!(s.as_str(), "docker" | "github-actions" | "rust" | "go"));
    plugin_candidates.push("quality-guard");
    if has_code_stack {
        plugin_candidates.push("build");
    }
    if has_ops_stack {
        plugin_candidates.push("architecture-ops");
    }

    let valid_plugins: Vec<_> = plugins::list(ws)
        .into_iter()
        .filter(|b| b.valid && b.status != Status::Deprecated)
        .collect();

    let mut recommended_plugins = Vec::new();
    let mut seen_plugins = BTreeSet::new();
    for cand in plugin_candidates {
        if valid_plugins.iter().any(|b| b.name == cand) && seen_plugins.insert(cand.to_string()) {
            recommended_plugins.push(cand.to_string());
        }
    }
    for bundle in &valid_plugins {
        let desc_tokens = text::token_set(&format!("{} {}", bundle.name, bundle.description));
        if text::jaccard(&stack_tokens, &desc_tokens) > 0.0
            && seen_plugins.insert(bundle.name.clone())
        {
            recommended_plugins.push(bundle.name.clone());
        }
    }

    let table = IndexTable::load(ws).ok();
    let is_active_skill = |name: &str| {
        Catalog::exists(ws, AssetType::Skill, name)
            && table
                .as_ref()
                .and_then(|t| t.status_for(&Catalog::path_of(AssetType::Skill, name)))
                != Some(Status::Deprecated)
    };

    let mut recommended_skills = Vec::new();
    let mut seen_skills = BTreeSet::new();
    for stack in &detected_stacks {
        let hints: &[&str] = match stack.as_str() {
            "rust" => &[
                "code-review",
                "debug-reproduce",
                "test-architect",
                "perf-profile",
                "security-audit",
                "simplify",
            ],
            "typescript-node" => &[
                "ui-design",
                "design-contract",
                "code-review",
                "test-architect",
                "debug-reproduce",
                "release-notes",
            ],
            "python" => &[
                "code-review",
                "debug-reproduce",
                "test-architect",
                "security-audit",
                "simplify",
            ],
            "go" => &[
                "code-review",
                "debug-reproduce",
                "test-architect",
                "perf-profile",
                "security-audit",
                "migration-safe",
            ],
            "docker" => &["migration-safe", "security-audit", "incident-postmortem"],
            "github-actions" => &["security-audit", "release-notes", "incident-postmortem"],
            _ => &[],
        };
        for &skill in hints {
            if is_active_skill(skill) && seen_skills.insert(skill.to_string()) {
                recommended_skills.push(skill.to_string());
            }
        }
    }

    for asset in Catalog::assets(ws) {
        if asset.asset_type != AssetType::Skill || !is_active_skill(&asset.name) {
            continue;
        }
        let asset_tokens = text::token_set(&format!("{} {}", asset.name, asset.description));
        if stack_tokens.intersection(&asset_tokens).next().is_some()
            && seen_skills.insert(asset.name.clone())
        {
            recommended_skills.push(asset.name);
        }
    }

    StackDetection {
        detected_stacks,
        recommended_profile,
        recommended_plugins,
        recommended_skills,
    }
}

/// Validates `manifest` against `ws`, renders clean TOML, and writes `<project_dir>/perac.toml`
/// only when `apply == true` (creating a `.bak-*` backup when updating an existing manifest).
pub fn init_project(
    project_dir: &Path,
    ws: &Workspace,
    manifest: &ProjectManifest,
    apply: bool,
) -> Result<(PathBuf, String, bool), PeracError> {
    if !project_dir.exists() || !project_dir.is_dir() {
        return Err(PeracError::Validation(format!(
            "project directory \"{}\" does not exist or is not a directory",
            project_dir.display()
        )));
    }
    validate_manifest(manifest, Some(ws))?;

    let mut rendered = toml::to_string_pretty(manifest)?;
    if !rendered.ends_with('\n') {
        rendered.push('\n');
    }

    let manifest_path = project_dir.join(MANIFEST_FILE);
    match fs::symlink_metadata(&manifest_path) {
        Ok(meta) => {
            if is_link_or_junction(&manifest_path, &meta) || !meta.is_file() {
                return Err(PeracError::PathConfinement(format!(
                    "{} must be a regular file, not a symlink or directory",
                    manifest_path.display()
                )));
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(PeracError::Io(err)),
    }

    if !apply {
        return Ok((manifest_path, rendered, false));
    }

    if manifest_path.exists() {
        let existing = fs::read_to_string(&manifest_path)?;
        if existing == rendered {
            return Ok((manifest_path, rendered, false));
        }
        let bak = backup_path(&manifest_path);
        fs::copy(&manifest_path, &bak)?;
    }

    fs::write(&manifest_path, rendered.as_bytes())?;
    Ok((manifest_path, rendered, true))
}

/// Loads and validates `<project_dir>/perac.toml`, returning `Ok(None)` when absent.
pub fn load_manifest(project_dir: &Path) -> Result<Option<ProjectManifest>, PeracError> {
    let manifest_path = project_dir.join(MANIFEST_FILE);
    match fs::symlink_metadata(&manifest_path) {
        Ok(meta) => {
            if is_link_or_junction(&manifest_path, &meta) || !meta.is_file() {
                return Err(PeracError::Validation(format!(
                    "{} must be a regular file",
                    manifest_path.display()
                )));
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(PeracError::Io(err)),
    }

    let raw = fs::read_to_string(&manifest_path)?;
    let manifest: ProjectManifest = toml::from_str(&raw)?;
    validate_manifest(&manifest, None)?;
    Ok(Some(manifest))
}

/// Walks upward from `start_dir` stopping at the first `perac.toml` (or after checking repo
/// root `.git`), returning `(project_dir, manifest)`.
pub fn find_project_manifest(start_dir: &Path) -> Option<(PathBuf, ProjectManifest)> {
    let abs = if start_dir.as_os_str().is_empty() {
        std::env::current_dir().ok()?
    } else {
        std::path::absolute(start_dir).ok()?
    };
    let normalized = normalize_link_target(&abs);

    let mut current = if fs::metadata(&normalized).is_ok_and(|meta| meta.is_file()) {
        normalized.parent()?.to_path_buf()
    } else {
        normalized
    };

    loop {
        let candidate = current.join(MANIFEST_FILE);
        if fs::symlink_metadata(&candidate).is_ok() {
            return match load_manifest(&current) {
                Ok(Some(manifest)) => Some((current, manifest)),
                _ => None,
            };
        }
        if current.join(".git").exists() {
            return None;
        }
        current = current.parent()?.to_path_buf();
    }
}

/// Loads `perac.toml` from `project_dir`, resolves the union of `profile` + `plugins` from `ws`,
/// syncs portable non-symlink files into project-local harness roots (`HarnessScope::Project`,
/// `copy_only: true`), and reports standing vs. carried token budget compliance.
pub fn sync_project(
    ws: &Workspace,
    project_dir: &Path,
    apply: bool,
    force: bool,
) -> Result<ProjectSyncReport, PeracError> {
    if !project_dir.exists() || !project_dir.is_dir() {
        return Err(PeracError::Validation(format!(
            "project directory \"{}\" does not exist or is not a directory",
            project_dir.display()
        )));
    }

    let manifest = load_manifest(project_dir)?.ok_or_else(|| {
        PeracError::Validation(format!(
            "no {MANIFEST_FILE} found in \"{}\"",
            project_dir.display()
        ))
    })?;

    let table = load_optional_index(ws)?;
    let (raw_skills, raw_agents, _raw_mcps) =
        sync::resolve_asset_union(ws, manifest.profile.as_deref(), None, &manifest.plugins)?;

    let mut skipped = Vec::new();
    let mut warnings = Vec::new();
    let active_skills: BTreeSet<String> = filter_active_assets(
        ws,
        table.as_ref(),
        AssetType::Skill,
        raw_skills,
        &mut skipped,
        &mut warnings,
    )
    .into_iter()
    .collect();
    let active_agents: BTreeSet<String> = filter_active_assets(
        ws,
        table.as_ref(),
        AssetType::Agent,
        raw_agents,
        &mut skipped,
        &mut warnings,
    )
    .into_iter()
    .collect();

    let all_measured = budget::measure(ws);
    let active_union_items: Vec<_> = all_measured
        .into_iter()
        .filter(|item| {
            item.status != Status::Deprecated
                && match item.asset_type {
                    AssetType::Skill => active_skills.contains(&item.name),
                    AssetType::Agent => active_agents.contains(&item.name),
                    AssetType::Mcp | AssetType::Plugin => false,
                }
        })
        .collect();

    let full_tokens = budget::total(&active_union_items);
    let carried_tokens = match manifest.sync_mode {
        SyncMode::Lazy => budget::lazy_mode_tokens(&active_union_items),
        SyncMode::Full => full_tokens,
    };
    let budget_ok = manifest.budget_max.is_none_or(|max| carried_tokens <= max);

    let mut base_overrides = BTreeMap::new();
    for kind in HarnessKind::ALL {
        let proj_root = harness::adapter(kind).default_project_root(project_dir);
        base_overrides.insert(kind, proj_root);
    }

    let sync_report = sync::plan_and_apply(
        ws,
        &SyncOptions {
            targets: manifest.harnesses.clone(),
            base_overrides,
            profile: manifest.profile.clone(),
            plugin: None,
            extra_plugins: manifest.plugins.clone(),
            mcp_servers: Vec::new(),
            scope: HarnessScope::Project,
            copy_only: true,
            mode: manifest.sync_mode,
            force,
            apply,
        },
    )?;

    let project_dir_str = normalize_link_target(project_dir)
        .to_string_lossy()
        .replace('\\', "/");

    Ok(ProjectSyncReport {
        project_dir: project_dir_str,
        sync_mode: manifest.sync_mode,
        full_tokens,
        carried_tokens,
        budget_ok,
        sync: sync_report,
    })
}

fn validate_manifest(manifest: &ProjectManifest, ws: Option<&Workspace>) -> Result<(), PeracError> {
    if manifest.version != MANIFEST_VERSION {
        return Err(PeracError::Validation(format!(
            "unsupported {MANIFEST_FILE} version {} — expected {MANIFEST_VERSION}",
            manifest.version
        )));
    }
    if manifest.budget_max == Some(0) {
        return Err(PeracError::Validation(
            "budget_max must be greater than 0".to_string(),
        ));
    }
    if let Some(ref ws_path) = manifest.workspace {
        let trimmed = ws_path.trim();
        if trimmed.is_empty() || trimmed.contains('\0') {
            return Err(PeracError::Validation(
                "perac.toml workspace override must not be empty or contain NUL".to_string(),
            ));
        }
    }
    if let Some(ref guardrails) = manifest.guardrails {
        validate_rel_subpath("guardrails", guardrails)?;
    }

    if let Some(ws) = ws {
        if let Some(ref profile_name) = manifest.profile {
            let profile = Profile::load(ws, profile_name)?;
            let broken = profile.unknown_entries(ws);
            if !broken.is_empty() {
                return Err(PeracError::Profile(format!(
                    "profiles/{profile_name}.json references missing asset(s): {}",
                    broken.join(", ")
                )));
            }
        }
        for plugin_name in &manifest.plugins {
            let _ = plugins::resolve_asset_selection(ws, plugin_name)?;
        }
    }

    Ok(())
}

fn validate_rel_subpath(field: &str, raw: &str) -> Result<(), PeracError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains('\0')
    {
        return Err(PeracError::Validation(format!(
            "perac.toml \"{field}\" path \"{raw}\" must be a safe relative path"
        )));
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(PeracError::Validation(format!(
            "perac.toml \"{field}\" path \"{raw}\" must not contain a drive prefix"
        )));
    }
    for comp in Path::new(trimmed).components() {
        if matches!(
            comp,
            Component::Prefix(_) | Component::RootDir | Component::ParentDir
        ) {
            return Err(PeracError::Validation(format!(
                "perac.toml \"{field}\" path \"{raw}\" must not traverse outside project directory"
            )));
        }
    }
    Ok(())
}
