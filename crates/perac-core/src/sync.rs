use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::harness::{self, HarnessKind, HarnessScope, McpServerSpec};
use crate::{AssetType, Catalog, IndexTable, PeracError, Profile, Status, Workspace};

/// Configuration for planning or applying workspace assets and MCP servers to harnesses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncOptions {
    pub targets: Vec<HarnessKind>,
    pub base_overrides: BTreeMap<HarnessKind, PathBuf>,
    pub profile: Option<String>,
    #[serde(default)]
    pub plugin: Option<String>,
    pub mcp_servers: Vec<McpServerSpec>,
    #[serde(default)]
    pub scope: HarnessScope,
    #[serde(default)]
    pub copy_only: bool,
    pub force: bool,
    pub apply: bool,
}

/// One planned or applied asset/MCP sync action for a specific harness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncAction {
    pub harness: HarnessKind,
    pub asset: String,
    pub action: String,
    pub applied: bool,
    pub backup: Option<String>,
}

/// Aggregate result returned by [`plan_and_apply`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncReport {
    pub apply: bool,
    pub actions: Vec<SyncAction>,
    pub skipped: Vec<String>,
    pub warnings: Vec<String>,
}

/// Plans or applies skill, agent, and MCP synchronization across the selected harnesses.
///
/// Dry-run by default (`opts.apply == false`): never mutates harness directories or configs.
/// Skips `Status::Deprecated` assets and honours `INDEX.md` harness support columns.
pub fn plan_and_apply(ws: &Workspace, opts: &SyncOptions) -> Result<SyncReport, PeracError> {
    let targets = resolve_sync_targets(&opts.targets, &opts.base_overrides);
    let table = load_optional_index(ws)?;

    let (raw_skills, raw_agents, raw_mcps) =
        select_assets(ws, opts.profile.as_deref(), opts.plugin.as_deref())?;
    let mut skipped = Vec::new();
    let mut warnings = Vec::new();

    let skills = filter_active_assets(
        ws,
        table.as_ref(),
        AssetType::Skill,
        raw_skills,
        &mut skipped,
        &mut warnings,
    );
    let agents = filter_active_assets(
        ws,
        table.as_ref(),
        AssetType::Agent,
        raw_agents,
        &mut skipped,
        &mut warnings,
    );
    let mcps = filter_active_assets(
        ws,
        table.as_ref(),
        AssetType::Mcp,
        raw_mcps,
        &mut skipped,
        &mut warnings,
    );

    let explicit_mcp_names: BTreeSet<&str> =
        opts.mcp_servers.iter().map(|s| s.name.as_str()).collect();
    let mut workspace_mcps = Vec::new();
    for name in mcps {
        if explicit_mcp_names.contains(name.as_str()) {
            continue;
        }
        if let Some(spec) = Catalog::load_mcp_manifest(ws, &name)? {
            workspace_mcps.push((Catalog::path_of(AssetType::Mcp, &name), spec));
        }
    }

    let skill_set: BTreeSet<&str> = skills.iter().map(String::as_str).collect();
    let agent_set: BTreeSet<&str> = agents.iter().map(String::as_str).collect();

    let mut actions = Vec::new();
    let mut warned_dev_mode = false;

    for kind in targets {
        let adapter = harness::adapter(kind);
        let base = opts
            .base_overrides
            .get(&kind)
            .cloned()
            .unwrap_or_else(|| adapter.default_root());

        for (asset_type, pool) in [(AssetType::Skill, &skills), (AssetType::Agent, &agents)] {
            for name in pool {
                let asset_path = Catalog::path_of(asset_type, name);
                if table
                    .as_ref()
                    .is_some_and(|t| !t.supports(kind.as_str(), &asset_path))
                {
                    skipped.push(format!("{asset_path} (not for {kind})"));
                    continue;
                }

                let collides =
                    skill_set.contains(name.as_str()) && agent_set.contains(name.as_str());
                let action = adapter.sync_asset_with_options(
                    ws,
                    &base,
                    asset_type,
                    name,
                    collides,
                    opts.force,
                    opts.copy_only,
                    opts.apply,
                )?;
                if action.action == "copied (developer mode off)" && !warned_dev_mode {
                    warnings.push(
                        "Windows Developer Mode is disabled (os error 1314); agent file(s) synced as tracked copies instead of symlinks".to_string(),
                    );
                    warned_dev_mode = true;
                }
                actions.push(action);
            }
        }

        for spec in &opts.mcp_servers {
            let reg = adapter.register_mcp_in_scope(&base, opts.scope, spec, opts.apply)?;
            actions.push(SyncAction {
                harness: kind,
                asset: format!("mcp/{}", spec.name),
                action: reg.action,
                applied: reg.applied,
                backup: reg.backup,
            });
        }

        for (asset_path, spec) in &workspace_mcps {
            if table
                .as_ref()
                .is_some_and(|t| !t.supports(kind.as_str(), asset_path))
            {
                skipped.push(format!("{asset_path} (not for {kind})"));
                continue;
            }
            let reg = adapter.register_mcp_in_scope(&base, opts.scope, spec, opts.apply)?;
            actions.push(SyncAction {
                harness: kind,
                asset: asset_path.clone(),
                action: reg.action,
                applied: reg.applied,
                backup: reg.backup,
            });
        }
    }

    Ok(SyncReport {
        apply: opts.apply,
        actions,
        skipped,
        warnings,
    })
}

fn resolve_sync_targets(
    requested: &[HarnessKind],
    base_overrides: &BTreeMap<HarnessKind, PathBuf>,
) -> Vec<HarnessKind> {
    if !requested.is_empty() {
        return normalize_targets(requested);
    }

    let detected: Vec<HarnessKind> = HarnessKind::ALL
        .iter()
        .copied()
        .filter(|&kind| {
            let base = base_overrides
                .get(&kind)
                .cloned()
                .unwrap_or_else(|| harness::adapter(kind).default_root());
            base.exists()
        })
        .collect();

    if detected.is_empty() {
        HarnessKind::CORE.to_vec()
    } else {
        detected
    }
}

pub(crate) fn normalize_targets(targets: &[HarnessKind]) -> Vec<HarnessKind> {
    if targets.is_empty() {
        return HarnessKind::ALL.to_vec();
    }
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();
    for &target in targets {
        if seen.insert(target) {
            ordered.push(target);
        }
    }
    ordered
}

pub(crate) fn load_optional_index(ws: &Workspace) -> Result<Option<IndexTable>, PeracError> {
    let index_path = ws.confine("INDEX.md")?;
    if !index_path.is_file() {
        return Ok(None);
    }
    Ok(Some(IndexTable::load(ws)?))
}

#[allow(clippy::type_complexity)]
fn select_assets(
    ws: &Workspace,
    profile_name: Option<&str>,
    plugin_name: Option<&str>,
) -> Result<(Vec<String>, Vec<String>, Vec<String>), PeracError> {
    if profile_name.is_some() && plugin_name.is_some() {
        return Err(PeracError::Validation(
            "cannot specify both profile and plugin — choose one".to_string(),
        ));
    }
    if let Some(name) = plugin_name {
        return crate::plugins::resolve_asset_selection(ws, name);
    }
    if let Some(name) = profile_name {
        let profile = Profile::load(ws, name)?;
        let broken = profile.unknown_entries(ws);
        if !broken.is_empty() {
            return Err(PeracError::Profile(format!(
                "profiles/{name}.json references missing asset(s): {}",
                broken.join(", ")
            )));
        }
        Ok((
            profile.select(ws, AssetType::Skill),
            profile.select(ws, AssetType::Agent),
            profile.select(ws, AssetType::Mcp),
        ))
    } else {
        Ok((
            Catalog::names(ws, AssetType::Skill),
            Catalog::names(ws, AssetType::Agent),
            Catalog::names(ws, AssetType::Mcp),
        ))
    }
}

fn filter_active_assets(
    ws: &Workspace,
    table: Option<&IndexTable>,
    asset_type: AssetType,
    names: Vec<String>,
    skipped: &mut Vec<String>,
    warnings: &mut Vec<String>,
) -> Vec<String> {
    let mut kept = Vec::new();
    for name in names {
        let asset_path = Catalog::path_of(asset_type, &name);
        if table.and_then(|t| t.status_for(&asset_path)) == Some(Status::Deprecated) {
            skipped.push(format!("{asset_path} (deprecated)"));
            continue;
        }
        if !Catalog::exists(ws, asset_type, &name) {
            warnings.push(format!("{asset_path}: missing entry file, skipping"));
            continue;
        }
        kept.push(name);
    }
    kept
}
