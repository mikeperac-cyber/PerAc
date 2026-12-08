use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::audit::{self, AuditSeverity};
use crate::checks::{self, Severity};
use crate::link_state::{bytes_hash, is_link_or_junction, normalize_link_target, path_starts_with};
use crate::sync;
use crate::{AssetType, Catalog, PeracError, Profile, Status, Workspace, plugins};

/// Supported `.perac-pack.json` lockfile schema version.
pub const PACK_VERSION: u32 = 1;

const MAX_TREE_DEPTH: usize = 64;

const PACK_SKIP_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "target",
    "dist",
    "__pycache__",
    ".venv",
    "venv",
];

/// Single file entry embedded inside a [`PackAsset`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackFile {
    pub rel_path: String,
    pub sha256: String,
    pub content_utf8: String,
}

/// Bundled workspace asset with deterministic SHA-256 integrity digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackAsset {
    pub asset_type: AssetType,
    pub name: String,
    pub path: String,
    pub sha256: String,
    pub files: Vec<PackFile>,
}

/// Portable, SHA-256-verified `.perac-pack.json` bundle manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeracPack {
    pub version: u32,
    pub name: String,
    pub created_at: String,
    pub description: String,
    pub trust_score: u8,
    pub assets: Vec<PackAsset>,
    pub profiles: Vec<String>,
    pub plugins: Vec<String>,
}

/// Options controlling [`export_pack`].
#[derive(Debug, Clone, Default)]
pub struct PackExportOptions {
    pub name: Option<String>,
    pub description: Option<String>,
    pub profile: Option<String>,
    pub plugin: Option<String>,
    pub allow_risky: bool,
}

pub(crate) struct SafeFileEntry {
    pub(crate) rel_path: String,
    pub(crate) src_path: PathBuf,
}

/// Exports non-deprecated workspace assets into a portable, SHA-256-verified [`PeracPack`].
///
/// Refuses export if `checks::run(ws)` reports secret, machine-path, local-override, or env-file
/// problems or if `audit::scan_workspace(ws)` reports non-waived `Critical` findings, unless
/// `opts.allow_risky` is `true`.
pub fn export_pack(ws: &Workspace, opts: &PackExportOptions) -> Result<PeracPack, PeracError> {
    if opts.profile.is_some() && opts.plugin.is_some() {
        return Err(PeracError::Validation(
            "cannot specify both profile and plugin — choose one".to_string(),
        ));
    }

    if let Some(ref custom_name) = opts.name {
        validate_pack_metadata_name(custom_name)?;
    }

    let check_report = checks::run(ws);
    let audit_report = audit::scan_workspace(ws)?;

    if !opts.allow_risky {
        let hygiene_blocks: Vec<String> = check_report
            .details
            .iter()
            .filter(|d| {
                d.severity == Severity::Problem
                    && matches!(
                        d.rule.as_str(),
                        "secrets" | "machine paths" | "local overrides" | "env files"
                    )
            })
            .map(|d| d.message.clone())
            .collect();
        if !hygiene_blocks.is_empty() {
            return Err(PeracError::Validation(format!(
                "refusing pack export due to secret, machine-path, local-override, or env-file finding(s): {} (use allow_risky to override)",
                hygiene_blocks.join("; ")
            )));
        }

        let critical_count = audit_report
            .findings
            .iter()
            .filter(|f| !f.waived && f.severity == AuditSeverity::Critical)
            .count();
        if critical_count > 0 {
            return Err(PeracError::Validation(format!(
                "refusing pack export due to {critical_count} critical security finding(s) (use allow_risky to override)"
            )));
        }
    }

    let table = sync::load_optional_index(ws)?;
    let (selected, profiles, plugins, default_desc) =
        select_export_targets(ws, opts, table.as_ref())?;

    let mut assets = Vec::new();
    for (asset_type, name) in selected {
        let asset_path = Catalog::path_of(asset_type, &name);
        if table
            .as_ref()
            .is_some_and(|t| t.status_for(&asset_path) == Some(Status::Deprecated))
        {
            continue;
        }
        if !Catalog::is_valid_name(&name) || !Catalog::exists(ws, asset_type, &name) {
            continue;
        }
        assets.push(build_pack_asset(ws, asset_type, &name, &asset_path)?);
    }

    let pack_name = resolve_pack_name(ws, opts, &profiles, &plugins)?;
    let description = opts
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            default_desc
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| {
            let noun = if assets.len() == 1 { "asset" } else { "assets" };
            format!("Portable PerAc pack ({} {noun})", assets.len())
        });

    Ok(PeracPack {
        version: PACK_VERSION,
        name: pack_name,
        created_at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
        description,
        trust_score: audit_report.trust_score,
        assets,
        profiles,
        plugins,
    })
}

/// Reads and verifies a `.perac-pack.json` file (schema version, relative paths, and SHA-256 digests).
pub fn load_and_verify_pack(path: &Path) -> Result<PeracPack, PeracError> {
    let meta = fs::symlink_metadata(path).map_err(|err| {
        PeracError::Validation(format!(
            "pack file \"{}\" cannot be inspected ({err})",
            path.display()
        ))
    })?;
    if !meta.is_file() {
        let resolved_is_file = fs::metadata(path).is_ok_and(|m| m.is_file());
        if !resolved_is_file {
            return Err(PeracError::Validation(format!(
                "pack path \"{}\" is not a regular file",
                path.display()
            )));
        }
    }

    let raw = fs::read_to_string(path).map_err(|err| {
        PeracError::Validation(format!("failed to read pack \"{}\": {err}", path.display()))
    })?;
    let pack: PeracPack = serde_json::from_str(&raw)?;
    verify_pack(&pack)?;
    Ok(pack)
}

/// Verifies all schema invariants, path safety rules, and SHA-256 hashes of `pack`.
pub(crate) fn verify_pack(pack: &PeracPack) -> Result<(), PeracError> {
    if pack.version != PACK_VERSION {
        return Err(PeracError::Validation(format!(
            "unsupported pack version {} (expected {PACK_VERSION})",
            pack.version
        )));
    }
    validate_pack_metadata_name(&pack.name)?;

    for item in pack.profiles.iter().chain(pack.plugins.iter()) {
        if item.trim().is_empty()
            || item.contains('\0')
            || item.contains("..")
            || item.contains('/')
            || item.contains('\\')
        {
            return Err(PeracError::Validation(format!(
                "invalid pack metadata entry \"{item}\""
            )));
        }
    }

    let mut seen_assets = HashSet::new();
    for asset in &pack.assets {
        if !Catalog::is_valid_name(&asset.name) {
            return Err(PeracError::Validation(format!(
                "invalid asset name \"{}\" in pack",
                asset.name
            )));
        }
        let expected_path = Catalog::path_of(asset.asset_type, &asset.name);
        if asset.path != expected_path {
            return Err(PeracError::Validation(format!(
                "pack asset \"{}\" has invalid path \"{}\" (expected \"{expected_path}\")",
                asset.name, asset.path
            )));
        }
        if !seen_assets.insert(asset.path.clone()) {
            return Err(PeracError::Validation(format!(
                "duplicate asset path \"{}\" in pack",
                asset.path
            )));
        }
        if asset.files.is_empty() {
            return Err(PeracError::Validation(format!(
                "pack asset \"{}\" contains no files",
                asset.path
            )));
        }

        let mut seen_files = HashSet::new();
        for file in &asset.files {
            validate_pack_rel_path(&file.rel_path)?;
            if !seen_files.insert(file.rel_path.clone()) {
                return Err(PeracError::Validation(format!(
                    "duplicate file path \"{}\" in pack asset \"{}\"",
                    file.rel_path, asset.path
                )));
            }
            if !is_lower_hex_sha256(&file.sha256) {
                return Err(PeracError::Validation(format!(
                    "invalid SHA-256 format for \"{}/{}\"",
                    asset.path, file.rel_path
                )));
            }
            let actual_file_hash = bytes_hash(file.content_utf8.as_bytes());
            if actual_file_hash != file.sha256 {
                return Err(PeracError::Validation(format!(
                    "SHA-256 verification failed for \"{}/{}\" (expected {}, got {actual_file_hash})",
                    asset.path, file.rel_path, file.sha256
                )));
            }
        }

        let has_entry = match asset.asset_type {
            AssetType::Skill => seen_files.contains("SKILL.md"),
            AssetType::Plugin => seen_files.contains("plugin.json"),
            AssetType::Mcp => {
                seen_files.contains("mcp.json")
                    || seen_files.contains("package.json")
                    || seen_files.contains("Cargo.toml")
            }
            AssetType::Agent => {
                asset.files.len() == 1 && seen_files.contains(&format!("{}.md", asset.name))
            }
        };
        if !has_entry {
            return Err(PeracError::Validation(format!(
                "pack asset \"{}\" is missing its required entry file",
                asset.path
            )));
        }

        let expected_asset_hash =
            compute_asset_sha256(asset.asset_type, &asset.name, &asset.path, &asset.files);
        if asset.sha256 != expected_asset_hash {
            return Err(PeracError::Validation(format!(
                "asset SHA-256 verification failed for \"{}\" (expected {}, got {expected_asset_hash})",
                asset.path, asset.sha256
            )));
        }
    }

    Ok(())
}

#[allow(clippy::type_complexity)]
fn select_export_targets(
    ws: &Workspace,
    opts: &PackExportOptions,
    table: Option<&crate::IndexTable>,
) -> Result<
    (
        BTreeSet<(AssetType, String)>,
        Vec<String>,
        Vec<String>,
        Option<String>,
    ),
    PeracError,
> {
    let mut selected = BTreeSet::new();

    if let Some(ref profile_name) = opts.profile {
        let profile = Profile::load(ws, profile_name)?;
        let broken = profile.unknown_entries(ws);
        if !broken.is_empty() {
            return Err(PeracError::Profile(format!(
                "profiles/{profile_name}.json references missing asset(s): {}",
                broken.join(", ")
            )));
        }
        for asset_type in [AssetType::Skill, AssetType::Agent, AssetType::Mcp] {
            for name in profile.select(ws, asset_type) {
                selected.insert((asset_type, name));
            }
        }
        return Ok((
            selected,
            vec![profile_name.clone()],
            Vec::new(),
            profile.description,
        ));
    }

    if let Some(ref plugin_name) = opts.plugin {
        let (skills, agents, mcp) = plugins::resolve_asset_selection(ws, plugin_name)?;
        for name in skills {
            selected.insert((AssetType::Skill, name));
        }
        for name in agents {
            selected.insert((AssetType::Agent, name));
        }
        for name in mcp {
            selected.insert((AssetType::Mcp, name));
        }
        selected.insert((AssetType::Plugin, plugin_name.clone()));
        let desc = plugins::get(ws, plugin_name)
            .ok()
            .map(|b| b.description)
            .filter(|s| !s.is_empty());
        return Ok((selected, Vec::new(), vec![plugin_name.clone()], desc));
    }

    let mut active_plugins = Vec::new();
    for &asset_type in AssetType::all() {
        for name in Catalog::names(ws, asset_type) {
            let asset_path = Catalog::path_of(asset_type, &name);
            if table.is_some_and(|t| t.status_for(&asset_path) == Some(Status::Deprecated)) {
                continue;
            }
            if asset_type == AssetType::Plugin {
                active_plugins.push(name.clone());
            }
            selected.insert((asset_type, name));
        }
    }

    Ok((selected, Profile::available(ws), active_plugins, None))
}

fn build_pack_asset(
    ws: &Workspace,
    asset_type: AssetType,
    name: &str,
    asset_path: &str,
) -> Result<PackAsset, PeracError> {
    let mut files = Vec::new();

    if asset_type == AssetType::Agent {
        let abs = ws.confine(asset_path)?;
        let bytes = fs::read(&abs)?;
        let content_utf8 = String::from_utf8(bytes).map_err(|_| {
            PeracError::Validation(format!(
                "{asset_path}: file must be valid UTF-8 to export into a pack"
            ))
        })?;
        let sha256 = bytes_hash(content_utf8.as_bytes());
        files.push(PackFile {
            rel_path: format!("{name}.md"),
            sha256,
            content_utf8,
        });
    } else {
        let abs_dir = ws.confine(asset_path)?;
        let entries = collect_safe_tree(&abs_dir, PACK_SKIP_DIRS)?;
        for entry in entries {
            validate_pack_rel_path(&entry.rel_path)?;
            if is_excluded_pack_rel_path(&entry.rel_path) {
                continue;
            }
            let bytes = fs::read(&entry.src_path)?;
            let content_utf8 = String::from_utf8(bytes).map_err(|_| {
                PeracError::Validation(format!(
                    "{asset_path}/{}: file must be valid UTF-8 to export into a pack",
                    entry.rel_path
                ))
            })?;
            let sha256 = bytes_hash(content_utf8.as_bytes());
            files.push(PackFile {
                rel_path: entry.rel_path,
                sha256,
                content_utf8,
            });
        }
        files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    }

    if files.is_empty() {
        return Err(PeracError::Validation(format!(
            "{asset_path}: contains no exportable files"
        )));
    }

    let sha256 = compute_asset_sha256(asset_type, name, asset_path, &files);
    Ok(PackAsset {
        asset_type,
        name: name.to_string(),
        path: asset_path.to_string(),
        sha256,
        files,
    })
}

fn is_excluded_pack_rel_path(rel_path: &str) -> bool {
    let mut segments = rel_path.split('/').peekable();
    while let Some(seg) = segments.next() {
        if segments.peek().is_none() {
            return checks::is_restricted_env_file_name(seg)
                || checks::is_local_override_file_name(seg);
        }
        if checks::is_restricted_env_file_name(seg) {
            return true;
        }
    }
    false
}

fn resolve_pack_name(
    ws: &Workspace,
    opts: &PackExportOptions,
    profiles: &[String],
    plugins: &[String],
) -> Result<String, PeracError> {
    if let Some(ref custom) = opts.name {
        let trimmed = custom.trim();
        validate_pack_metadata_name(trimmed)?;
        return Ok(trimmed.to_string());
    }
    if opts.profile.is_some()
        && let Some(p) = profiles.first()
    {
        return Ok(p.clone());
    }
    if opts.plugin.is_some()
        && let Some(pl) = plugins.first()
    {
        return Ok(pl.clone());
    }
    let dir_name = ws
        .root()
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "." && *s != ".." && !s.contains(['/', '\\', ':']));
    Ok(dir_name.unwrap_or("perac-pack").to_string())
}

fn validate_pack_metadata_name(name: &str) -> Result<(), PeracError> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| c.is_control())
        || trimmed.contains(['/', '\\'])
        || trimmed.contains("..")
        || has_windows_drive_prefix(trimmed)
    {
        return Err(PeracError::Validation(format!(
            "invalid pack name \"{name}\""
        )));
    }
    Ok(())
}

pub(crate) fn compute_asset_sha256(
    asset_type: AssetType,
    name: &str,
    path: &str,
    files: &[PackFile],
) -> String {
    let mut sorted: Vec<&PackFile> = files.iter().collect();
    sorted.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));

    let mut hasher = Sha256::new();
    hasher.update(b"ASSET\0");
    hasher.update(asset_type.as_str().as_bytes());
    hasher.update(b"\0");
    hasher.update(name.as_bytes());
    hasher.update(b"\0");
    hasher.update(path.as_bytes());
    hasher.update(b"\0");

    for file in sorted {
        hasher.update(b"F\0");
        hasher.update(file.rel_path.as_bytes());
        hasher.update(b"\0");
        hasher.update(file.sha256.as_bytes());
        hasher.update(b"\0");
    }

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

pub(crate) fn validate_pack_rel_path(rel_path: &str) -> Result<(), PeracError> {
    if rel_path.is_empty()
        || rel_path.contains('\0')
        || rel_path.contains('\\')
        || rel_path.starts_with('/')
        || has_windows_drive_prefix(rel_path)
    {
        return Err(PeracError::Validation(format!(
            "invalid pack relative path \"{rel_path}\""
        )));
    }
    for seg in rel_path.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(PeracError::Validation(format!(
                "invalid pack relative path \"{rel_path}\""
            )));
        }
    }
    Ok(())
}

fn is_lower_hex_sha256(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn has_windows_drive_prefix(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Walks `root_dir` safely (rejecting symlink/junction escapes and directory cycles) and returns
/// all regular files with forward-slash relative paths.
pub(crate) fn collect_safe_tree(
    root_dir: &Path,
    skip_dirs: &[&str],
) -> Result<Vec<SafeFileEntry>, PeracError> {
    let canon_root = fs::canonicalize(root_dir).map_err(|err| {
        PeracError::PathConfinement(format!(
            "cannot resolve directory \"{}\": {err}",
            root_dir.display()
        ))
    })?;
    if !canon_root.is_dir() {
        return Err(PeracError::Validation(format!(
            "path \"{}\" is not a directory",
            root_dir.display()
        )));
    }
    let mut ancestors = HashSet::new();
    ancestors.insert(normalize_link_target(&canon_root));
    let mut files = Vec::new();
    walk_safe_dir(
        &canon_root,
        &canon_root,
        "",
        0,
        skip_dirs,
        &mut ancestors,
        &mut files,
    )?;
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(files)
}

fn walk_safe_dir(
    canon_root: &Path,
    current_dir: &Path,
    rel_prefix: &str,
    depth: usize,
    skip_dirs: &[&str],
    ancestors: &mut HashSet<PathBuf>,
    out: &mut Vec<SafeFileEntry>,
) -> Result<(), PeracError> {
    if depth > MAX_TREE_DEPTH {
        return Err(PeracError::Validation(
            "directory exceeds maximum nesting depth".to_string(),
        ));
    }

    let mut dir_entries: Vec<_> = fs::read_dir(current_dir)?.collect::<Result<Vec<_>, _>>()?;
    dir_entries.sort_by_key(|e| e.file_name());

    for entry in dir_entries {
        let entry_path = entry.path();
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            return Err(PeracError::Validation(format!(
                "non-UTF8 filename encountered at \"{}\"",
                entry_path.display()
            )));
        };

        let rel_path = if rel_prefix.is_empty() {
            name_str.to_string()
        } else {
            format!("{rel_prefix}/{name_str}")
        };

        let meta = fs::symlink_metadata(&entry_path)?;
        let is_link = is_link_or_junction(&entry_path, &meta);

        let (is_dir, is_file, norm_canon, resolved_path) = if is_link {
            let canon_target = fs::canonicalize(&entry_path).map_err(|err| {
                PeracError::PathConfinement(format!(
                    "symlink \"{}\" is dangling or escapes \"{}\": {err}",
                    entry_path.display(),
                    canon_root.display()
                ))
            })?;
            if !path_starts_with(&canon_target, canon_root) {
                return Err(PeracError::PathConfinement(format!(
                    "symlink \"{}\" escapes \"{}\"",
                    entry_path.display(),
                    canon_root.display()
                )));
            }
            let norm = normalize_link_target(&canon_target);
            if canon_target.is_dir() && ancestors.contains(&norm) {
                return Err(PeracError::Validation(format!(
                    "cyclic symlink detected at \"{}\"",
                    entry_path.display()
                )));
            }
            (
                canon_target.is_dir(),
                canon_target.is_file(),
                Some(norm),
                canon_target,
            )
        } else {
            (meta.is_dir(), meta.is_file(), None, entry_path.clone())
        };

        if is_dir {
            if skip_dirs.contains(&name_str) {
                continue;
            }
            let key = match norm_canon {
                Some(n) => n,
                None => normalize_link_target(&fs::canonicalize(&resolved_path)?),
            };
            if !ancestors.insert(key.clone()) {
                return Err(PeracError::Validation(format!(
                    "cyclic directory detected at \"{}\"",
                    entry_path.display()
                )));
            }
            let res = walk_safe_dir(
                canon_root,
                &resolved_path,
                &rel_path,
                depth + 1,
                skip_dirs,
                ancestors,
                out,
            );
            ancestors.remove(&key);
            res?;
        } else if is_file {
            out.push(SafeFileEntry {
                rel_path,
                src_path: resolved_path,
            });
        }
    }

    Ok(())
}
