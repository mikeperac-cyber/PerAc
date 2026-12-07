use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::harness::{self, HarnessKind, McpServerSpec};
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
    let targets = normalize_targets(&opts.targets);
    let table = load_optional_index(ws)?;

    let (raw_skills, raw_agents) =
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
                let action = adapter.sync_asset(
                    ws, &base, asset_type, name, collides, opts.force, opts.apply,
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
            let reg = adapter.register_mcp(&base, spec, opts.apply)?;
            actions.push(SyncAction {
                harness: kind,
                asset: format!("mcp/{}", spec.name),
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

fn select_assets(
    ws: &Workspace,
    profile_name: Option<&str>,
    plugin_name: Option<&str>,
) -> Result<(Vec<String>, Vec<String>), PeracError> {
    if profile_name.is_some() && plugin_name.is_some() {
        return Err(PeracError::Validation(
            "cannot specify both profile and plugin — choose one".to_string(),
        ));
    }
    if let Some(name) = plugin_name {
        let (skills, agents, _mcp) = crate::plugins::resolve_asset_selection(ws, name)?;
        return Ok((skills, agents));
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
        ))
    } else {
        Ok((
            Catalog::names(ws, AssetType::Skill),
            Catalog::names(ws, AssetType::Agent),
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
