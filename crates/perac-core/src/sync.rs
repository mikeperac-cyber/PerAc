use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::harness::{self, HarnessKind, HarnessScope, McpServerSpec};
use crate::link_state::{is_link_or_junction, normalize_link_target, same_normalized_path};
use crate::{AssetType, Catalog, IndexTable, PeracError, Profile, Status, Workspace};

/// Skill directory name generated for Zero-Bloat Lazy Sync Mode.
pub const LAZY_ROUTER_SKILL_NAME: &str = "perac-router";

/// Compact standing description used by the Lazy Mode router skill (~41 tokens).
pub const LAZY_ROUTER_DESCRIPTION: &str = "Use when starting any non-trivial task to fetch the best matching specialized skill or workflow on demand via the PerAc MCP resolve_skill tool.";

pub(crate) const LAZY_ROUTER_REL_DIR: &str = ".perac-generated/perac-router";
pub(crate) const LAZY_ROUTER_REL_SKILL_MD: &str = ".perac-generated/perac-router/SKILL.md";

/// Controls whether `sync` links/generates all selected skills or only the `perac-router` stub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncMode {
    #[default]
    Full,
    Lazy,
}

impl SyncMode {
    /// Canonical lowercase identifier (`"full"` or `"lazy"`).
    pub fn as_str(self) -> &'static str {
        match self {
            SyncMode::Full => "full",
            SyncMode::Lazy => "lazy",
        }
    }
}

impl fmt::Display for SyncMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SyncMode {
    type Err = PeracError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "full" => Ok(SyncMode::Full),
            "lazy" => Ok(SyncMode::Lazy),
            other => Err(PeracError::Validation(format!(
                "unknown sync mode \"{other}\" — expected full or lazy"
            ))),
        }
    }
}

/// Configuration for planning or applying workspace assets and MCP servers to harnesses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncOptions {
    pub targets: Vec<HarnessKind>,
    pub base_overrides: BTreeMap<HarnessKind, PathBuf>,
    pub profile: Option<String>,
    #[serde(default)]
    pub plugin: Option<String>,
    #[serde(default)]
    pub extra_plugins: Vec<String>,
    pub mcp_servers: Vec<McpServerSpec>,
    #[serde(default)]
    pub scope: HarnessScope,
    #[serde(default)]
    pub copy_only: bool,
    #[serde(default)]
    pub mode: SyncMode,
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

pub(crate) fn render_lazy_router_skill_md() -> String {
    format!(
        "---\n\
         name: {LAZY_ROUTER_SKILL_NAME}\n\
         description: {LAZY_ROUTER_DESCRIPTION}\n\
         evals: none\n\
         ---\n\n\
         # PerAc On-Demand Skill Router\n\n\
         This harness is synced in Zero-Bloat Lazy Mode. Specialized skills stay out of standing\n\
         context and are loaded on demand via the `perac` MCP server.\n\n\
         ## Usage\n\n\
         1. Call `resolve_skill` with `{{ \"query\": \"<task summary>\", \"limit\": 3, \"include_body\": true }}`.\n\
         2. For multi-phase work, also consult `recommend_workflow` for ordered phases and matching plugins.\n\
         3. Apply the returned skill instructions directly to the active task.\n"
    )
}

/// Generates or refreshes `<workspace>/.perac-generated/perac-router/SKILL.md` deterministically.
pub fn ensure_lazy_router_skill(ws: &Workspace) -> Result<PathBuf, PeracError> {
    let gen_root = ws.confine(".perac-generated")?;
    if let Ok(meta) = fs::symlink_metadata(&gen_root)
        && is_link_or_junction(&gen_root, &meta)
    {
        return Err(PeracError::PathConfinement(
            ".perac-generated must not be a symlink".to_string(),
        ));
    }

    let router_dir = ws.confine(LAZY_ROUTER_REL_DIR)?;
    if let Ok(meta) = fs::symlink_metadata(&router_dir)
        && is_link_or_junction(&router_dir, &meta)
    {
        return Err(PeracError::PathConfinement(format!(
            "{LAZY_ROUTER_REL_DIR} must not be a symlink"
        )));
    }
    fs::create_dir_all(&router_dir)?;

    let skill_md = ws.confine(LAZY_ROUTER_REL_SKILL_MD)?;
    if let Ok(meta) = fs::symlink_metadata(&skill_md)
        && is_link_or_junction(&skill_md, &meta)
    {
        return Err(PeracError::PathConfinement(format!(
            "{LAZY_ROUTER_REL_SKILL_MD} must not be a symlink"
        )));
    }

    let expected = render_lazy_router_skill_md();
    let needs_write = fs::read_to_string(&skill_md).ok().as_deref() != Some(expected.as_str());
    if needs_write {
        fs::write(&skill_md, expected.as_bytes())?;
    }
    Ok(skill_md)
}

/// Plans or applies skill, agent, and MCP synchronization across the selected harnesses.
///
/// Dry-run by default (`opts.apply == false`): never mutates harness directories or configs.
/// Skips `Status::Deprecated` assets and honours `INDEX.md` harness support columns.
pub fn plan_and_apply(ws: &Workspace, opts: &SyncOptions) -> Result<SyncReport, PeracError> {
    let targets = resolve_sync_targets(&opts.targets, &opts.base_overrides);
    let table = load_optional_index(ws)?;

    let (raw_skills, raw_agents, raw_mcps) = resolve_asset_union(
        ws,
        opts.profile.as_deref(),
        opts.plugin.as_deref(),
        &opts.extra_plugins,
    )?;
    let mut skipped = Vec::new();
    let mut warnings = Vec::new();

    let skills = if opts.mode == SyncMode::Full {
        filter_active_assets(
            ws,
            table.as_ref(),
            AssetType::Skill,
            raw_skills,
            &mut skipped,
            &mut warnings,
        )
    } else {
        filter_active_assets(
            ws,
            table.as_ref(),
            AssetType::Skill,
            raw_skills,
            &mut Vec::new(),
            &mut Vec::new(),
        )
    };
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

    let mut effective_mcps = opts.mcp_servers.clone();
    if opts.mode == SyncMode::Lazy
        && !explicit_mcp_names.contains("perac")
        && !workspace_mcps.iter().any(|(_, spec)| spec.name == "perac")
    {
        effective_mcps.push(default_perac_mcp_spec(ws, opts.scope));
    }

    if opts.mode == SyncMode::Lazy && opts.apply {
        ensure_lazy_router_skill(ws)?;
    }

    let all_ws_skills = if opts.mode == SyncMode::Lazy && opts.force {
        Catalog::names(ws, AssetType::Skill)
    } else {
        Vec::new()
    };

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

        if opts.mode == SyncMode::Lazy {
            let router_action =
                harness::sync_lazy_router(ws, kind, &base, opts.force, opts.copy_only, opts.apply)?;
            actions.push(router_action);

            let mut active_agent_dests = BTreeSet::new();
            for name in &agents {
                let asset_path = Catalog::path_of(AssetType::Agent, name);
                if table
                    .as_ref()
                    .is_some_and(|t| !t.supports(kind.as_str(), &asset_path))
                {
                    skipped.push(format!("{asset_path} (not for {kind})"));
                    continue;
                }
                let collides =
                    skill_set.contains(name.as_str()) && agent_set.contains(name.as_str());
                if let Some(dest) = adapter.asset_dest(&base, AssetType::Agent, name, collides) {
                    active_agent_dests.insert(normalize_link_target(&dest));
                }
                let action = adapter.sync_asset_with_options(
                    ws,
                    &base,
                    AssetType::Agent,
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

            if opts.force {
                let removed = harness::cleanup_stale_skills_for_lazy(
                    ws,
                    kind,
                    &base,
                    &all_ws_skills,
                    &active_agent_dests,
                    opts.apply,
                )?;
                actions.extend(removed);
            }
        } else {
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

            if !skills.iter().any(|s| s == LAZY_ROUTER_SKILL_NAME)
                && let Some(cleanup_action) =
                    harness::cleanup_lazy_router_if_present(ws, kind, &base, opts.apply)?
            {
                actions.push(cleanup_action);
            }
        }

        for spec in &effective_mcps {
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

fn default_perac_mcp_spec(ws: &Workspace, scope: HarnessScope) -> McpServerSpec {
    let args = if scope == HarnessScope::Project {
        vec!["mcp".to_string()]
    } else {
        let default_ws = Workspace::resolve_default(None);
        if same_normalized_path(ws.root(), &default_ws) {
            vec!["mcp".to_string()]
        } else {
            vec![
                "--workspace".to_string(),
                ws.root().to_string_lossy().replace('\\', "/"),
                "mcp".to_string(),
            ]
        }
    };
    McpServerSpec {
        name: "perac".to_string(),
        command: "perac".to_string(),
        args,
        env: BTreeMap::new(),
    }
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
pub(crate) fn resolve_asset_union(
    ws: &Workspace,
    profile_name: Option<&str>,
    plugin_name: Option<&str>,
    extra_plugins: &[String],
) -> Result<(Vec<String>, Vec<String>, Vec<String>), PeracError> {
    if profile_name.is_some() && plugin_name.is_some() {
        return Err(PeracError::Validation(
            "cannot specify both profile and plugin — choose one".to_string(),
        ));
    }

    let mut plugins_to_load = BTreeSet::new();
    if let Some(name) = plugin_name {
        plugins_to_load.insert(name);
    }
    for name in extra_plugins {
        plugins_to_load.insert(name.as_str());
    }

    if profile_name.is_none() && plugins_to_load.is_empty() {
        return Ok((
            Catalog::names(ws, AssetType::Skill),
            Catalog::names(ws, AssetType::Agent),
            Catalog::names(ws, AssetType::Mcp),
        ));
    }

    let mut skill_set = BTreeSet::new();
    let mut agent_set = BTreeSet::new();
    let mut mcp_set = BTreeSet::new();

    if let Some(name) = profile_name {
        let profile = Profile::load(ws, name)?;
        let broken = profile.unknown_entries(ws);
        if !broken.is_empty() {
            return Err(PeracError::Profile(format!(
                "profiles/{name}.json references missing asset(s): {}",
                broken.join(", ")
            )));
        }
        skill_set.extend(profile.select(ws, AssetType::Skill));
        agent_set.extend(profile.select(ws, AssetType::Agent));
        mcp_set.extend(profile.select(ws, AssetType::Mcp));
    }

    for name in plugins_to_load {
        let (p_skills, p_agents, p_mcps) = crate::plugins::resolve_asset_selection(ws, name)?;
        skill_set.extend(p_skills);
        agent_set.extend(p_agents);
        mcp_set.extend(p_mcps);
    }

    Ok((
        skill_set.into_iter().collect(),
        agent_set.into_iter().collect(),
        mcp_set.into_iter().collect(),
    ))
}

pub(crate) fn filter_active_assets(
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
