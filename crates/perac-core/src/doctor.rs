use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::harness::{
    self, HarnessAdapter, HarnessKind, McpCheckState, backup_existing_dest,
    create_or_fallback_copy, render_generated_asset, render_generated_content,
    write_generated_file,
};
use crate::link_state::{
    LinkStatus, backup_path, is_link_or_junction, normalize_link_target, remove_link_only,
    target_inside_workspace,
};
use crate::sync::{
    LAZY_ROUTER_REL_DIR, LAZY_ROUTER_SKILL_NAME, SyncMode, ensure_lazy_router_skill,
    load_optional_index, normalize_targets, render_lazy_router_skill_md,
};
use crate::{AssetType, Catalog, PeracError, Status, Workspace};

/// Options controlling a multi-harness `doctor::audit` run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorOptions {
    pub targets: Vec<HarnessKind>,
    pub base_overrides: BTreeMap<HarnessKind, PathBuf>,
    pub expected_mcps: Vec<String>,
    pub fix: bool,
    pub apply: bool,
}

/// Portable health counts for one harness target (omits host-specific paths).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessHealth {
    pub target: HarnessKind,
    pub present: bool,
    #[serde(default)]
    pub sync_mode: SyncMode,
    pub linked: usize,
    pub missing: usize,
    pub dangling: usize,
    pub foreign: usize,
    pub copy: usize,
    pub drifted: usize,
    pub orphan: usize,
    pub expected: usize,
}

impl HarnessHealth {
    fn new(target: HarnessKind, present: bool) -> Self {
        Self {
            target,
            present,
            sync_mode: SyncMode::Full,
            linked: 0,
            missing: 0,
            dangling: 0,
            foreign: 0,
            copy: 0,
            drifted: 0,
            orphan: 0,
            expected: 0,
        }
    }
}

/// One mechanical repair planned (`applied == false`) or performed (`applied == true`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairItem {
    pub harness: HarnessKind,
    pub asset: String,
    pub action: String,
    pub applied: bool,
    pub backup: Option<String>,
}

/// Full cross-harness health audit report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorReport {
    pub ok: bool,
    pub per_harness: Vec<HarnessHealth>,
    pub repairs: Vec<RepairItem>,
    pub hook_enabled: bool,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

/// Audits link health, orphaned links, deprecated still-linked assets, MCP registrations,
/// and git hook status across selected harnesses, optionally repairing mechanical issues.
pub fn audit(ws: &Workspace, opts: &DoctorOptions) -> Result<DoctorReport, PeracError> {
    let targets = normalize_targets(&opts.targets);
    let table = load_optional_index(ws)?;

    let skills = collect_existing_names(ws, AssetType::Skill);
    let agents = collect_existing_names(ws, AssetType::Agent);
    let skill_set: BTreeSet<&str> = skills.iter().map(String::as_str).collect();
    let agent_set: BTreeSet<&str> = agents.iter().map(String::as_str).collect();

    struct DoctorAsset {
        asset_type: AssetType,
        name: String,
        asset_path: String,
        deprecated: bool,
        collides: bool,
    }

    let mut prepared_assets = Vec::with_capacity(skills.len() + agents.len());
    for (asset_type, pool) in [(AssetType::Skill, &skills), (AssetType::Agent, &agents)] {
        for name in pool {
            let asset_path = Catalog::path_of(asset_type, name);
            let deprecated =
                table.as_ref().and_then(|t| t.status_for(&asset_path)) == Some(Status::Deprecated);
            let collides = skill_set.contains(name.as_str()) && agent_set.contains(name.as_str());
            prepared_assets.push(DoctorAsset {
                asset_type,
                name: name.clone(),
                asset_path,
                deprecated,
                collides,
            });
        }
    }

    let mut warnings = Vec::new();
    let mut errors = Vec::new();
    let mut repairs = Vec::new();
    let mut per_harness = Vec::new();

    let hook_enabled = check_git_hook(ws, &mut warnings);

    for kind in targets {
        let adapter = harness::adapter(kind);
        let base = opts
            .base_overrides
            .get(&kind)
            .cloned()
            .unwrap_or_else(|| adapter.default_root());
        let present = base.exists();

        let mut health = HarnessHealth::new(kind, present);
        if !present {
            per_harness.push(health);
            continue;
        }

        let mut claimed_dests = BTreeSet::new();

        if let Some((router_dest, router_status)) = harness::inspect_lazy_router(ws, kind, &base) {
            health.sync_mode = SyncMode::Lazy;
            claimed_dests.insert(normalize_link_target(&router_dest));
            health.expected += 1;
            let router_display_path = Catalog::path_of(AssetType::Skill, LAZY_ROUTER_SKILL_NAME);
            let ctx = AuditContext {
                ws,
                kind,
                asset_type: AssetType::Skill,
                name: LAZY_ROUTER_SKILL_NAME,
                asset_path: &router_display_path,
                repo_rel: LAZY_ROUTER_REL_DIR,
                dest: Some(&router_dest),
                opts,
            };
            process_asset_status(
                &ctx,
                router_status,
                &mut health,
                &mut repairs,
                &mut warnings,
                &mut errors,
            )?;
        }

        for asset in &prepared_assets {
            if health.sync_mode == SyncMode::Lazy && asset.asset_type == AssetType::Skill {
                continue;
            }
            if table
                .as_ref()
                .is_some_and(|t| !t.supports(kind.as_str(), &asset.asset_path))
            {
                continue;
            }

            let dest = adapter.asset_dest(&base, asset.asset_type, &asset.name, asset.collides);
            if let Some(ref d) = dest {
                claimed_dests.insert(normalize_link_target(d));
            }

            if asset.deprecated {
                let status =
                    adapter.inspect_asset(ws, &base, asset.asset_type, &asset.name, asset.collides);
                if !matches!(status, LinkStatus::Missing) {
                    warnings.push(format!(
                        "{kind}: {} is deprecated and still linked — unlink it or restore its status in INDEX.md",
                        asset.asset_path
                    ));
                }
                continue;
            }

            health.expected += 1;
            let status =
                adapter.inspect_asset(ws, &base, asset.asset_type, &asset.name, asset.collides);
            let ctx = AuditContext {
                ws,
                kind,
                asset_type: asset.asset_type,
                name: &asset.name,
                asset_path: &asset.asset_path,
                repo_rel: &asset.asset_path,
                dest: dest.as_deref(),
                opts,
            };
            process_asset_status(
                &ctx,
                status,
                &mut health,
                &mut repairs,
                &mut warnings,
                &mut errors,
            )?;
        }

        count_orphans(ws, kind, &base, &claimed_dests, &mut health, &mut warnings);

        let mut expected_mcps = opts.expected_mcps.clone();
        if health.sync_mode == SyncMode::Lazy && !expected_mcps.iter().any(|m| m == "perac") {
            expected_mcps.push("perac".to_string());
        }

        audit_mcps(
            adapter.as_ref(),
            kind,
            &base,
            &expected_mcps,
            &mut warnings,
            &mut errors,
        );

        per_harness.push(health);
    }

    Ok(DoctorReport {
        ok: errors.is_empty(),
        per_harness,
        repairs,
        hook_enabled,
        warnings,
        errors,
    })
}

struct AuditContext<'a> {
    ws: &'a Workspace,
    kind: HarnessKind,
    asset_type: AssetType,
    name: &'a str,
    asset_path: &'a str,
    repo_rel: &'a str,
    dest: Option<&'a Path>,
    opts: &'a DoctorOptions,
}

fn process_asset_status(
    ctx: &AuditContext<'_>,
    status: LinkStatus,
    health: &mut HarnessHealth,
    repairs: &mut Vec<RepairItem>,
    warnings: &mut Vec<String>,
    errors: &mut Vec<String>,
) -> Result<(), PeracError> {
    let kind = ctx.kind;
    let asset_path = ctx.asset_path;
    match status {
        LinkStatus::Linked { .. } => health.linked += 1,
        LinkStatus::Missing => health.missing += 1,
        LinkStatus::Dangling { target } => {
            if ctx.opts.fix {
                if kind.uses_generated_rules() {
                    if repair_generated_rule(ctx, health, repairs)? {
                        return Ok(());
                    }
                } else if ctx.opts.apply {
                    if let Some(dest) = ctx.dest {
                        if ctx.asset_type == AssetType::Skill && ctx.name == LAZY_ROUTER_SKILL_NAME
                        {
                            ensure_lazy_router_skill(ctx.ws)?;
                        }
                        let repo_path = ctx.ws.confine(ctx.repo_rel)?;
                        remove_link_only(dest)?;
                        let action = create_or_fallback_copy(
                            &repo_path,
                            dest,
                            ctx.asset_type == AssetType::Skill,
                            "re-linked",
                        )?;
                        if action == "re-linked" {
                            health.linked += 1;
                        } else {
                            health.copy += 1;
                        }
                        repairs.push(RepairItem {
                            harness: kind,
                            asset: asset_path.to_string(),
                            action,
                            applied: true,
                            backup: None,
                        });
                        return Ok(());
                    }
                } else {
                    repairs.push(RepairItem {
                        harness: kind,
                        asset: asset_path.to_string(),
                        action: "would re-link".to_string(),
                        applied: false,
                        backup: None,
                    });
                }
            }
            health.dangling += 1;
            errors.push(format!("{kind}: {asset_path}: dangling link -> {target}"));
        }
        LinkStatus::Foreign { target } => {
            health.foreign += 1;
            warnings.push(format!(
                "{kind}: {asset_path}: points outside workspace ({target})"
            ));
        }
        LinkStatus::Copy { drifted: true } => {
            if kind.uses_generated_rules()
                && ctx.opts.fix
                && repair_generated_rule(ctx, health, repairs)?
            {
                return Ok(());
            }
            health.copy += 1;
            health.drifted += 1;
            errors.push(format!(
                "{kind}: {asset_path}: drifted from workspace — merge changes or repair"
            ));
        }
        LinkStatus::Copy { drifted: false } => {
            if ctx.opts.fix {
                if ctx.opts.apply {
                    if let Some(dest) = ctx.dest {
                        if ctx.asset_type == AssetType::Skill && ctx.name == LAZY_ROUTER_SKILL_NAME
                        {
                            ensure_lazy_router_skill(ctx.ws)?;
                        }
                        let repo_path = ctx.ws.confine(ctx.repo_rel)?;
                        let bak = backup_path(dest);
                        let bak_name = bak.file_name().map(|s| s.to_string_lossy().into_owned());
                        fs::rename(dest, &bak)?;
                        match crate::link_state::create_link(
                            &repo_path,
                            dest,
                            ctx.asset_type == AssetType::Skill,
                        ) {
                            Ok(()) => {
                                health.linked += 1;
                                repairs.push(RepairItem {
                                    harness: kind,
                                    asset: asset_path.to_string(),
                                    action: "replaced copy".to_string(),
                                    applied: true,
                                    backup: bak_name,
                                });
                                return Ok(());
                            }
                            Err(err) => {
                                // Restore original copy so no asset is lost when symlink privilege is absent.
                                let _ = fs::rename(&bak, dest);
                                health.copy += 1;
                                warnings.push(format!(
                                    "{kind}: {asset_path}: could not replace copy with link ({err})"
                                ));
                                return Ok(());
                            }
                        }
                    }
                } else {
                    repairs.push(RepairItem {
                        harness: kind,
                        asset: asset_path.to_string(),
                        action: "would replace copy".to_string(),
                        applied: false,
                        backup: None,
                    });
                }
            }
            health.copy += 1;
            warnings.push(format!(
                "{kind}: {asset_path}: copy (identical now, will drift)"
            ));
        }
        LinkStatus::Orphan => {
            health.orphan += 1;
            warnings.push(format!(
                "{kind}: {asset_path}: local copy with no counterpart in workspace"
            ));
        }
    }
    Ok(())
}

fn repair_generated_rule(
    ctx: &AuditContext<'_>,
    health: &mut HarnessHealth,
    repairs: &mut Vec<RepairItem>,
) -> Result<bool, PeracError> {
    if ctx.opts.apply {
        let Some(dest) = ctx.dest else {
            return Ok(false);
        };
        let expected = if ctx.asset_type == AssetType::Skill && ctx.name == LAZY_ROUTER_SKILL_NAME {
            render_generated_content(
                ctx.kind,
                AssetType::Skill,
                LAZY_ROUTER_SKILL_NAME,
                &render_lazy_router_skill_md(),
            )
        } else {
            render_generated_asset(ctx.ws, ctx.kind, ctx.asset_type, ctx.name)?
        };
        let Some(expected) = expected else {
            return Ok(false);
        };
        let backup = backup_existing_dest(dest)?;
        write_generated_file(dest, &expected)?;
        health.linked += 1;
        repairs.push(RepairItem {
            harness: ctx.kind,
            asset: ctx.asset_path.to_string(),
            action: "regenerated".to_string(),
            applied: true,
            backup,
        });
        return Ok(true);
    }

    repairs.push(RepairItem {
        harness: ctx.kind,
        asset: ctx.asset_path.to_string(),
        action: "would regenerate".to_string(),
        applied: false,
        backup: None,
    });
    Ok(false)
}

fn collect_existing_names(ws: &Workspace, asset_type: AssetType) -> Vec<String> {
    let names = Catalog::names(ws, asset_type);
    if asset_type == AssetType::Agent {
        return names;
    }
    names
        .into_iter()
        .filter(|name| Catalog::exists(ws, asset_type, name))
        .collect()
}

fn count_orphans(
    ws: &Workspace,
    kind: HarnessKind,
    base: &Path,
    claimed_dests: &BTreeSet<PathBuf>,
    health: &mut HarnessHealth,
    warnings: &mut Vec<String>,
) {
    for sub in ["skills", "agents", "rules", "instructions"] {
        let dir = base.join(sub);
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(name_str) = file_name.to_str() else {
                continue;
            };
            if name_str.starts_with('.') || name_str == "README.md" {
                continue;
            }
            let full = entry.path();
            if claimed_dests.contains(&normalize_link_target(&full)) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&full) else {
                continue;
            };
            if !is_link_or_junction(&full, &meta) {
                continue;
            }
            let Ok(raw_target) = fs::read_link(&full) else {
                continue;
            };
            let resolved = if raw_target.is_relative() {
                dir.join(&raw_target)
            } else {
                raw_target
            };
            if target_inside_workspace(ws, &resolved) {
                health.orphan += 1;
                warnings.push(format!(
                    "{kind}: {sub}/{name_str}: orphaned link into workspace"
                ));
            }
        }
    }
}

fn audit_mcps(
    adapter: &dyn HarnessAdapter,
    kind: HarnessKind,
    base: &Path,
    expected_mcps: &[String],
    warnings: &mut Vec<String>,
    errors: &mut Vec<String>,
) {
    for mcp_name in expected_mcps {
        match adapter.inspect_mcp(base, mcp_name) {
            McpCheckState::Registered => {}
            McpCheckState::MissingConfig => warnings.push(format!(
                "{kind}: mcp/{mcp_name}: MCP config file does not exist"
            )),
            McpCheckState::NotRegistered => warnings.push(format!(
                "{kind}: mcp/{mcp_name}: not registered in MCP config"
            )),
            McpCheckState::InvalidConfig { reason } => errors.push(format!(
                "{kind}: mcp/{mcp_name}: invalid MCP config ({reason})"
            )),
        }
    }
}

fn check_git_hook(ws: &Workspace, warnings: &mut Vec<String>) -> bool {
    let Ok(hook_file) = ws.confine("hooks/pre-commit") else {
        return false;
    };
    if !hook_file.is_file() {
        return false;
    }

    let output = Command::new("git")
        .args(["config", "--get", "core.hooksPath"])
        .current_dir(ws.root())
        .output();

    let hooks_path = match output {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        _ => String::new(),
    };

    if hooks_path == "hooks" {
        true
    } else {
        let shown = if hooks_path.is_empty() {
            "unset"
        } else {
            &hooks_path
        };
        warnings.push(format!(
            "pre-commit hook not enabled (core.hooksPath is {shown})"
        ));
        false
    }
}
