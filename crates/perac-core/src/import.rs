use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::audit::{self, AuditReport, AuditSeverity};
use crate::budget::{self, BudgetItem, Collision};
use crate::catalog::parse_mcp_manifest_value;
use crate::link_state::{is_link_or_junction, path_starts_with};
use crate::pack::{self, PeracPack, collect_safe_tree, validate_pack_rel_path};
use crate::route;
use crate::starter::EMPTY_INDEX_MD;
use crate::{
    AssetType, Catalog, HARNESS_NAMES, IndexRow, IndexTable, PeracError, Status, Workspace,
    parse_frontmatter, text,
};

const COLLISION_THRESHOLD: f64 = 0.5;
static QUARANTINE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Options controlling [`run_import`].
#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    pub source: String,
    pub name_override: Option<String>,
    pub subpath: Option<String>,
    pub git_ref: Option<String>,
    pub apply: bool,
    pub allow_risky: bool,
}

/// Normalized preview entry for a single asset discovered in an import source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedAssetPreview {
    pub asset_type: AssetType,
    pub name: String,
    pub target_path: String,
    pub normalized_notes: Vec<String>,
    pub token_delta: usize,
}

/// Full quarantine inspection, simulation, and application summary returned by [`run_import`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportReport {
    pub source: String,
    pub applied: bool,
    pub blocked_by_security: bool,
    pub assets: Vec<ImportedAssetPreview>,
    pub audit: AuditReport,
    pub new_collisions: Vec<Collision>,
    pub route_accuracy_before: Option<f64>,
    pub route_accuracy_after: Option<f64>,
    pub warnings: Vec<String>,
}

enum SourceKind {
    Git(String),
    Local(PathBuf),
}

enum StagedOrigin {
    Pack(PeracPack),
    SingleFile {
        file_name: String,
        default_name: Option<String>,
    },
    Directory {
        default_name: Option<String>,
    },
}

struct StagedFile {
    rel_path: String,
    bytes: Vec<u8>,
}

struct StagedAsset {
    asset_type: AssetType,
    name: String,
    target_path: String,
    description: String,
    harnesses_cell: String,
    files: Vec<StagedFile>,
    normalized_notes: Vec<String>,
    token_delta: usize,
    bundled_eval_task: Option<(String, String)>,
}

struct TempQuarantine {
    path: PathBuf,
}

impl TempQuarantine {
    fn new() -> Result<Self, PeracError> {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        for _ in 0..64 {
            let seq = QUARANTINE_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = base.join(format!("perac-quarantine-{pid}-{seq}"));
            match fs::create_dir(&candidate) {
                Ok(()) => return Ok(Self { path: candidate }),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(PeracError::Io(err)),
            }
        }
        Err(PeracError::Other(
            "failed to allocate unique quarantine staging directory".to_string(),
        ))
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempQuarantine {
    fn drop(&mut self) {
        if fs::remove_dir_all(&self.path).is_err() {
            clear_readonly_recursive(&self.path);
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly_recursive(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if is_link_or_junction(&path, &meta) {
                continue;
            }
            let mut perms = meta.permissions();
            if perms.readonly() {
                perms.set_readonly(false);
                let _ = fs::set_permissions(&path, perms);
            }
            if meta.is_dir() {
                clear_readonly_recursive(&path);
            }
        }
    }
}

#[cfg(not(windows))]
fn clear_readonly_recursive(_dir: &Path) {}

struct RollbackGuard {
    created_files: Vec<PathBuf>,
    created_asset_dirs: Vec<PathBuf>,
    created_parent_dirs: Vec<PathBuf>,
    restores: Vec<(PathBuf, Option<String>)>,
    committed: bool,
}

impl RollbackGuard {
    fn new() -> Self {
        Self {
            created_files: Vec::new(),
            created_asset_dirs: Vec::new(),
            created_parent_dirs: Vec::new(),
            restores: Vec::new(),
            committed: false,
        }
    }

    fn commit(&mut self) {
        self.committed = true;
    }
}

impl Drop for RollbackGuard {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        for file in self.created_files.iter().rev() {
            let _ = fs::remove_file(file);
        }
        for dir in self.created_asset_dirs.iter().rev() {
            let _ = fs::remove_dir_all(dir);
        }
        for (path, original) in self.restores.iter().rev() {
            match original {
                Some(content) => {
                    let _ = fs::write(path, content);
                }
                None => {
                    let _ = fs::remove_file(path);
                }
            }
        }
        for dir in self.created_parent_dirs.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
}

/// Imports external skills, agents, MCP manifests, plugins, or `.perac-pack.json` bundles
/// through an isolated quarantine pipeline.
///
/// Dry-run by default (`opts.apply == false`). When `opts.apply == true`, blocks installation if
/// any non-waived `Critical` security finding is present unless `opts.allow_risky` is `true`.
pub fn run_import(ws: &Workspace, opts: &ImportOptions) -> Result<ImportReport, PeracError> {
    let source_kind = validate_and_classify_options(opts)?;
    let name_override = opts
        .name_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let quarantine = TempQuarantine::new()?;
    let staged_dir = quarantine.path().join("staged");
    fs::create_dir_all(&staged_dir)?;

    let origin = stage_source(quarantine.path(), &staged_dir, &source_kind, opts)?;

    // Scan raw staged content BEFORE normalization modifies anything.
    let audit = audit::scan_path(&staged_dir)?;
    let has_critical = audit
        .findings
        .iter()
        .any(|f| !f.waived && f.severity == AuditSeverity::Critical);
    let blocked_by_security = has_critical && !opts.allow_risky;

    let mut candidates = detect_and_normalize_assets(ws, &staged_dir, origin, name_override)?;
    if candidates.is_empty() {
        return Err(PeracError::Validation(format!(
            "no PerAc assets detected in \"{}\"",
            opts.source.trim()
        )));
    }

    ensure_unique_targets(&candidates)?;

    let (new_collisions, route_accuracy_before, route_accuracy_after, mut warnings) =
        simulate_impact(ws, &candidates)?;

    if opts.apply && blocked_by_security {
        warnings.push(
            "import blocked: critical security findings detected (pass allow_risky to override)"
                .to_string(),
        );
        return Ok(build_report(
            opts.source.trim(),
            false,
            true,
            &candidates,
            audit,
            new_collisions,
            route_accuracy_before,
            route_accuracy_after,
            warnings,
        ));
    }

    let mut applied = false;
    if opts.apply {
        apply_candidates(ws, &mut candidates)?;
        applied = true;
    } else {
        for cand in &candidates {
            if let Ok(target_abs) = ws.confine(&cand.target_path)
                && fs::symlink_metadata(&target_abs).is_ok()
            {
                warnings.push(format!(
                    "{} already exists in workspace (apply will refuse overwrite; use name_override)",
                    cand.target_path
                ));
            }
        }
    }

    Ok(build_report(
        opts.source.trim(),
        applied,
        blocked_by_security,
        &candidates,
        audit,
        new_collisions,
        route_accuracy_before,
        route_accuracy_after,
        warnings,
    ))
}

#[allow(clippy::too_many_arguments)]
fn build_report(
    source: &str,
    applied: bool,
    blocked_by_security: bool,
    candidates: &[StagedAsset],
    audit: AuditReport,
    new_collisions: Vec<Collision>,
    route_accuracy_before: Option<f64>,
    route_accuracy_after: Option<f64>,
    warnings: Vec<String>,
) -> ImportReport {
    let assets = candidates
        .iter()
        .map(|c| ImportedAssetPreview {
            asset_type: c.asset_type,
            name: c.name.clone(),
            target_path: c.target_path.clone(),
            normalized_notes: c.normalized_notes.clone(),
            token_delta: c.token_delta,
        })
        .collect();

    ImportReport {
        source: source.to_string(),
        applied,
        blocked_by_security,
        assets,
        audit,
        new_collisions,
        route_accuracy_before,
        route_accuracy_after,
        warnings,
    }
}

fn validate_and_classify_options(opts: &ImportOptions) -> Result<SourceKind, PeracError> {
    let source = opts.source.trim();
    if source.is_empty() {
        return Err(PeracError::Validation(
            "import source cannot be empty".to_string(),
        ));
    }
    if source.starts_with('-') || source.chars().any(|c| c.is_control()) {
        return Err(PeracError::Validation(format!(
            "invalid import source \"{source}\" — leading '-' and control characters are not allowed"
        )));
    }

    if let Some(ref ov) = opts.name_override {
        let trimmed = ov.trim();
        if !Catalog::is_valid_name(trimmed) {
            return Err(PeracError::Validation(format!(
                "invalid name override \"{trimmed}\" — expected ^[a-z0-9][a-z0-9-]*$"
            )));
        }
    }

    if let Some(ref sp) = opts.subpath {
        validate_subpath(sp)?;
    }

    if let Some(ref git_ref) = opts.git_ref {
        validate_git_ref(git_ref)?;
    }

    if let Some(rest) = source.strip_prefix("github:") {
        let url = expand_github_shorthand(rest, source)?;
        return Ok(SourceKind::Git(url));
    }

    if is_git_source(source) {
        if source.chars().any(char::is_whitespace) {
            return Err(PeracError::Validation(format!(
                "invalid git source URL \"{source}\" — whitespace is not allowed"
            )));
        }
        return Ok(SourceKind::Git(source.to_string()));
    }

    if opts.git_ref.is_some() {
        return Err(PeracError::Validation(
            "--ref is only supported for Git sources".to_string(),
        ));
    }

    Ok(SourceKind::Local(PathBuf::from(source)))
}

fn validate_git_ref(git_ref: &str) -> Result<(), PeracError> {
    if git_ref.is_empty()
        || git_ref.starts_with('-')
        || git_ref.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(PeracError::Validation(format!(
            "invalid git ref \"{git_ref}\""
        )));
    }
    Ok(())
}

fn validate_subpath(subpath: &str) -> Result<(), PeracError> {
    let trimmed = subpath.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.chars().any(|c| c.is_control())
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || has_windows_drive_prefix(trimmed)
    {
        return Err(PeracError::Validation(format!(
            "invalid subpath \"{subpath}\""
        )));
    }

    for comp in Path::new(trimmed).components() {
        if matches!(
            comp,
            Component::Prefix(_) | Component::RootDir | Component::ParentDir
        ) {
            return Err(PeracError::Validation(format!(
                "invalid subpath \"{subpath}\" — traversal and absolute paths are not allowed"
            )));
        }
    }

    for seg in trimmed.split(['/', '\\']) {
        if seg == ".." {
            return Err(PeracError::Validation(format!(
                "invalid subpath \"{subpath}\" — '..' is not allowed"
            )));
        }
    }

    Ok(())
}

fn expand_github_shorthand(rest: &str, original: &str) -> Result<String, PeracError> {
    let Some((owner, repo)) = rest.split_once('/') else {
        return Err(PeracError::Validation(format!(
            "invalid github shorthand \"{original}\" — expected github:<owner>/<repo>"
        )));
    };
    let valid_segment = |seg: &str| {
        !seg.is_empty()
            && seg != "."
            && seg != ".."
            && !seg.starts_with('-')
            && seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
    };
    if !valid_segment(owner) || !valid_segment(repo) {
        return Err(PeracError::Validation(format!(
            "invalid github shorthand \"{original}\" — expected github:<owner>/<repo>"
        )));
    }
    Ok(format!("https://github.com/{owner}/{repo}.git"))
}

fn is_git_source(source: &str) -> bool {
    let lower = source.to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("ssh://")
        || lower.starts_with("git://")
        || lower.starts_with("file://")
        || lower.starts_with("git@")
        || lower.ends_with(".git")
}

fn has_windows_drive_prefix(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn stage_source(
    quarantine_root: &Path,
    staged_dir: &Path,
    source_kind: &SourceKind,
    opts: &ImportOptions,
) -> Result<StagedOrigin, PeracError> {
    match source_kind {
        SourceKind::Git(url) => {
            let clone_dir = quarantine_root.join("clone");
            let mut cmd = Command::new("git");
            cmd.env("GIT_TERMINAL_PROMPT", "0")
                .stdin(Stdio::null())
                .args(["clone", "--depth", "1", "--single-branch"]);
            if let Some(ref git_ref) = opts.git_ref {
                cmd.arg("--branch").arg(git_ref);
            }
            cmd.arg("--").arg(url).arg(&clone_dir);

            let out = cmd.output().map_err(|err| {
                PeracError::Validation(format!("failed to invoke git clone: {err}"))
            })?;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(PeracError::Validation(format!(
                    "git clone failed for \"{url}\": {stderr}"
                )));
            }

            let target = resolve_confined_subpath(&clone_dir, opts.subpath.as_deref())?;
            let hint = name_hint_from_git(url, opts.subpath.as_deref());
            stage_resolved_path(&target, staged_dir, hint)
        }
        SourceKind::Local(local_path) => {
            let meta = fs::symlink_metadata(local_path).map_err(|err| {
                PeracError::Validation(format!(
                    "import source \"{}\" cannot be inspected ({err})",
                    local_path.display()
                ))
            })?;
            let is_file = meta.is_file()
                || (is_link_or_junction(local_path, &meta)
                    && fs::metadata(local_path).is_ok_and(|m| m.is_file()));

            if is_file {
                if opts.subpath.is_some() {
                    return Err(PeracError::Validation(
                        "--subpath cannot be used when importing a single file".to_string(),
                    ));
                }
                let hint = name_hint_from_local_file(local_path);
                return stage_single_file(local_path, staged_dir, hint);
            }

            let target = resolve_confined_subpath(local_path, opts.subpath.as_deref())?;
            let hint = name_hint_from_local_dir(local_path, opts.subpath.as_deref());
            stage_resolved_path(&target, staged_dir, hint)
        }
    }
}

fn resolve_confined_subpath(root: &Path, subpath: Option<&str>) -> Result<PathBuf, PeracError> {
    let canon_root = fs::canonicalize(root).map_err(|err| {
        PeracError::Validation(format!(
            "source directory \"{}\" cannot be resolved ({err})",
            root.display()
        ))
    })?;
    if !canon_root.is_dir() {
        return Err(PeracError::Validation(format!(
            "source path \"{}\" is not a directory",
            root.display()
        )));
    }

    let Some(raw_sub) = subpath.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(canon_root);
    };

    let mut cur = canon_root.clone();
    for seg in raw_sub.split(['/', '\\']) {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(PeracError::PathConfinement(raw_sub.to_string()));
        }
        cur.push(seg);
        let meta = fs::symlink_metadata(&cur).map_err(|err| {
            PeracError::Validation(format!(
                "subpath \"{raw_sub}\" does not exist in source ({err})"
            ))
        })?;
        if is_link_or_junction(&cur, &meta) {
            let canon_next = fs::canonicalize(&cur).map_err(|_| {
                PeracError::PathConfinement(format!("dangling symlink at subpath \"{raw_sub}\""))
            })?;
            if !path_starts_with(&canon_next, &canon_root) {
                return Err(PeracError::PathConfinement(format!(
                    "symlink at subpath \"{raw_sub}\" escapes source root"
                )));
            }
            cur = canon_next;
        }
    }

    let canon_target = fs::canonicalize(&cur).map_err(|err| {
        PeracError::PathConfinement(format!("subpath \"{raw_sub}\" cannot be resolved ({err})"))
    })?;
    if !path_starts_with(&canon_target, &canon_root) {
        return Err(PeracError::PathConfinement(format!(
            "subpath \"{raw_sub}\" escapes source root"
        )));
    }
    Ok(canon_target)
}

fn stage_resolved_path(
    target: &Path,
    staged_dir: &Path,
    default_name: Option<String>,
) -> Result<StagedOrigin, PeracError> {
    let meta = fs::symlink_metadata(target)?;
    if meta.is_file() {
        return stage_single_file(target, staged_dir, default_name);
    }
    if !meta.is_dir() {
        return Err(PeracError::Validation(format!(
            "import source \"{}\" is neither a file nor a directory",
            target.display()
        )));
    }

    let entries = collect_safe_tree(target, &[".git"])?;
    for entry in entries {
        let dest = staged_dir.join(entry.rel_path.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&entry.src_path, &dest)?;
    }

    if staged_dir.join(".perac-pack.json").is_file()
        && !staged_dir.join("SKILL.md").is_file()
        && !staged_dir.join("plugin.json").is_file()
        && !staged_dir.join("mcp.json").is_file()
    {
        return stage_pack_into_dir(&staged_dir.join(".perac-pack.json"), staged_dir);
    }

    Ok(StagedOrigin::Directory { default_name })
}

fn stage_single_file(
    file_path: &Path,
    staged_dir: &Path,
    default_name: Option<String>,
) -> Result<StagedOrigin, PeracError> {
    let file_name = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| {
            PeracError::Validation(format!("invalid filename \"{}\"", file_path.display()))
        })?
        .to_string();

    if looks_like_pack_file(file_path, &file_name) {
        return stage_pack_into_dir(file_path, staged_dir);
    }

    let dest = staged_dir.join(&file_name);
    fs::copy(file_path, &dest)?;
    Ok(StagedOrigin::SingleFile {
        file_name,
        default_name,
    })
}

fn looks_like_pack_file(path: &Path, file_name: &str) -> bool {
    if file_name.ends_with(".perac-pack.json") {
        return true;
    }
    if file_name.to_ascii_lowercase().ends_with(".json")
        && !file_name.eq_ignore_ascii_case("mcp.json")
        && !file_name.eq_ignore_ascii_case("plugin.json")
        && let Ok(raw) = fs::read_to_string(path)
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
        && let Some(obj) = val.as_object()
    {
        return obj.contains_key("version") && obj.contains_key("assets");
    }
    false
}

fn stage_pack_into_dir(pack_path: &Path, staged_dir: &Path) -> Result<StagedOrigin, PeracError> {
    let pack = pack::load_and_verify_pack(pack_path)?;
    // Clear any existing .perac-pack.json so audit::scan_path scans the materialized assets cleanly.
    let self_pack = staged_dir.join(".perac-pack.json");
    if self_pack.exists() {
        let _ = fs::remove_file(&self_pack);
    }

    for asset in &pack.assets {
        if asset.asset_type == AssetType::Agent {
            let dest = staged_dir.join("agents").join(format!("{}.md", asset.name));
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            if let Some(file) = asset.files.first() {
                fs::write(dest, file.content_utf8.as_bytes())?;
            }
        } else {
            let base = staged_dir.join(asset.path.replace('/', std::path::MAIN_SEPARATOR_STR));
            for file in &asset.files {
                validate_pack_rel_path(&file.rel_path)?;
                let dest = base.join(file.rel_path.replace('/', std::path::MAIN_SEPARATOR_STR));
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(dest, file.content_utf8.as_bytes())?;
            }
        }
    }

    Ok(StagedOrigin::Pack(pack))
}

fn name_hint_from_git(url: &str, subpath: Option<&str>) -> Option<String> {
    if let Some(sub) = subpath
        && let Some(last) = sub
            .trim()
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
        && !last.is_empty()
    {
        return Some(last.strip_suffix(".md").unwrap_or(last).to_string());
    }
    let trimmed = url.trim_end_matches('/');
    let tail = trimmed.rsplit(['/', ':']).next()?;
    let stem = tail.strip_suffix(".git").unwrap_or(tail);
    (!stem.is_empty()).then(|| stem.to_string())
}

fn name_hint_from_local_file(path: &Path) -> Option<String> {
    let file_name = path.file_name().and_then(|s| s.to_str())?;
    if file_name.eq_ignore_ascii_case("SKILL.md") || file_name.eq_ignore_ascii_case("mcp.json") {
        let direct = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(str::to_string);
        if direct.is_some() {
            return direct;
        }
        return fs::canonicalize(path).ok().and_then(|canon| {
            canon
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .map(str::to_string)
        });
    }
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_string)
}

fn name_hint_from_local_dir(path: &Path, subpath: Option<&str>) -> Option<String> {
    if let Some(sub) = subpath
        && let Some(last) = sub
            .trim()
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
        && !last.is_empty()
    {
        return Some(last.to_string());
    }
    let direct = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::to_string);
    if direct.is_some() {
        return direct;
    }
    fs::canonicalize(path).ok().and_then(|canon| {
        canon
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::to_string)
    })
}

fn detect_and_normalize_assets(
    ws: &Workspace,
    staged_dir: &Path,
    origin: StagedOrigin,
    name_override: Option<&str>,
) -> Result<Vec<StagedAsset>, PeracError> {
    match origin {
        StagedOrigin::Pack(pack) => normalize_pack_assets(ws, pack, name_override),
        StagedOrigin::SingleFile {
            file_name,
            default_name,
        } => {
            if file_name.eq_ignore_ascii_case("SKILL.md") {
                build_skill_asset(
                    ws,
                    staged_dir,
                    staged_dir,
                    name_override,
                    default_name.as_deref(),
                )
                .map(|a| vec![a])
            } else if file_name.eq_ignore_ascii_case("mcp.json")
                || file_name.to_ascii_lowercase().ends_with(".json")
            {
                build_mcp_assets(
                    staged_dir,
                    &staged_dir.join(&file_name),
                    name_override,
                    default_name.as_deref(),
                )
            } else if file_name.to_ascii_lowercase().ends_with(".md") {
                build_agent_asset(
                    ws,
                    staged_dir,
                    &staged_dir.join(&file_name),
                    name_override,
                    default_name.as_deref(),
                )
                .map(|a| vec![a])
            } else {
                Err(PeracError::Validation(format!(
                    "unsupported single-file import \"{file_name}\""
                )))
            }
        }
        StagedOrigin::Directory { default_name } => {
            if staged_dir.join("plugin.json").is_file() {
                build_plugin_asset(staged_dir, name_override, default_name.as_deref())
                    .map(|a| vec![a])
            } else if staged_dir.join("SKILL.md").is_file() {
                build_skill_asset(
                    ws,
                    staged_dir,
                    staged_dir,
                    name_override,
                    default_name.as_deref(),
                )
                .map(|a| vec![a])
            } else if staged_dir.join("mcp.json").is_file() {
                build_mcp_assets(
                    staged_dir,
                    &staged_dir.join("mcp.json"),
                    name_override,
                    default_name.as_deref(),
                )
            } else if has_workspace_layout(staged_dir) {
                detect_workspace_layout_assets(ws, staged_dir, name_override)
            } else if let Some(agent_file) = find_sole_root_agent_md(staged_dir)? {
                let stem = agent_file
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_string);
                build_agent_asset(
                    ws,
                    staged_dir,
                    &agent_file,
                    name_override,
                    stem.as_deref().or(default_name.as_deref()),
                )
                .map(|a| vec![a])
            } else {
                Err(PeracError::Validation(
                    "could not detect SKILL.md, plugin.json, mcp.json, agent .md, or workspace layout in import source".to_string(),
                ))
            }
        }
    }
}

fn normalize_pack_assets(
    ws: &Workspace,
    pack: PeracPack,
    name_override: Option<&str>,
) -> Result<Vec<StagedAsset>, PeracError> {
    if pack.assets.is_empty() {
        return Err(PeracError::Validation(
            "pack contains no assets to import".to_string(),
        ));
    }
    if name_override.is_some() && pack.assets.len() != 1 {
        return Err(PeracError::Validation(
            "--name override can only be used when importing a single asset".to_string(),
        ));
    }

    let mut out = Vec::with_capacity(pack.assets.len());
    for asset in pack.assets {
        let mut notes = Vec::new();
        let raw_name = name_override.unwrap_or(&asset.name);
        let slug = resolve_slug(raw_name, "imported-asset", &mut notes);

        match asset.asset_type {
            AssetType::Skill => {
                let mut files = Vec::with_capacity(asset.files.len());
                let mut desc = String::new();
                for file in asset.files {
                    if file.rel_path == "SKILL.md" {
                        let has_eval_in_ws = workspace_has_eval_task(ws, AssetType::Skill, &slug);
                        let norm = normalize_markdown_asset(
                            &file.content_utf8,
                            &slug,
                            has_eval_in_ws,
                            &mut notes,
                        );
                        desc = norm.description;
                        files.push(StagedFile {
                            rel_path: file.rel_path,
                            bytes: norm.content.into_bytes(),
                        });
                    } else {
                        files.push(StagedFile {
                            rel_path: file.rel_path,
                            bytes: file.content_utf8.into_bytes(),
                        });
                    }
                }
                let token_delta = text::estimate_tokens(&format!("{slug}: {desc}"));
                out.push(StagedAsset {
                    asset_type: AssetType::Skill,
                    target_path: Catalog::path_of(AssetType::Skill, &slug),
                    name: slug,
                    description: desc,
                    harnesses_cell: "—".to_string(),
                    files,
                    normalized_notes: notes,
                    token_delta,
                    bundled_eval_task: None,
                });
            }
            AssetType::Agent => {
                let raw_text = asset
                    .files
                    .first()
                    .map(|f| f.content_utf8.as_str())
                    .unwrap_or("");
                let has_eval_in_ws = workspace_has_eval_task(ws, AssetType::Agent, &slug);
                let norm = normalize_markdown_asset(raw_text, &slug, has_eval_in_ws, &mut notes);
                let token_delta = text::estimate_tokens(&format!("{slug}: {}", norm.description));
                out.push(StagedAsset {
                    asset_type: AssetType::Agent,
                    target_path: Catalog::path_of(AssetType::Agent, &slug),
                    files: vec![StagedFile {
                        rel_path: format!("{slug}.md"),
                        bytes: norm.content.into_bytes(),
                    }],
                    name: slug,
                    description: norm.description,
                    harnesses_cell: "—".to_string(),
                    normalized_notes: notes,
                    token_delta,
                    bundled_eval_task: None,
                });
            }
            AssetType::Mcp => {
                let mut desc = format!("MCP server {slug}");
                let mut files = Vec::with_capacity(asset.files.len());
                for file in asset.files {
                    if file.rel_path == "mcp.json" {
                        let (normalized_json, maybe_desc) =
                            canonicalize_single_mcp_json(&slug, &file.content_utf8, &mut notes)?;
                        if let Some(d) = maybe_desc {
                            desc = d;
                        }
                        files.push(StagedFile {
                            rel_path: file.rel_path,
                            bytes: normalized_json.into_bytes(),
                        });
                    } else {
                        if file.rel_path == "package.json"
                            && let Ok(val) = serde_json::from_str::<Value>(&file.content_utf8)
                            && let Some(d) = val.get("description").and_then(Value::as_str)
                            && !d.trim().is_empty()
                        {
                            desc = normalize_ws(d);
                        }
                        files.push(StagedFile {
                            rel_path: file.rel_path,
                            bytes: file.content_utf8.into_bytes(),
                        });
                    }
                }
                out.push(StagedAsset {
                    asset_type: AssetType::Mcp,
                    target_path: Catalog::path_of(AssetType::Mcp, &slug),
                    name: slug,
                    description: desc,
                    harnesses_cell: "—".to_string(),
                    files,
                    normalized_notes: notes,
                    token_delta: 0,
                    bundled_eval_task: None,
                });
            }
            AssetType::Plugin => {
                let mut desc = String::new();
                let mut harnesses_cell = "—".to_string();
                let mut files = Vec::with_capacity(asset.files.len());
                for file in asset.files {
                    if file.rel_path == "plugin.json" {
                        let (norm_json, p_desc, p_harnesses) =
                            normalize_plugin_json(&file.content_utf8, &slug, &mut notes)?;
                        desc = p_desc;
                        harnesses_cell = p_harnesses;
                        files.push(StagedFile {
                            rel_path: file.rel_path,
                            bytes: norm_json.into_bytes(),
                        });
                    } else {
                        files.push(StagedFile {
                            rel_path: file.rel_path,
                            bytes: file.content_utf8.into_bytes(),
                        });
                    }
                }
                out.push(StagedAsset {
                    asset_type: AssetType::Plugin,
                    target_path: Catalog::path_of(AssetType::Plugin, &slug),
                    name: slug,
                    description: desc,
                    harnesses_cell,
                    files,
                    normalized_notes: notes,
                    token_delta: 0,
                    bundled_eval_task: None,
                });
            }
        }
    }
    Ok(out)
}

fn has_workspace_layout(dir: &Path) -> bool {
    ["skills", "agents", "mcp", "plugins"]
        .iter()
        .any(|sub| dir.join(sub).is_dir())
}

fn find_sole_root_agent_md(dir: &Path) -> Result<Option<PathBuf>, PeracError> {
    let mut candidates = Vec::new();
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !name.to_ascii_lowercase().ends_with(".md") {
            continue;
        }
        let upper = name.to_ascii_uppercase();
        if matches!(
            upper.as_str(),
            "README.MD" | "INDEX.MD" | "CHANGELOG.MD" | "LICENSE.MD" | "_TEMPLATE.MD"
        ) || name.starts_with('_')
            || name.starts_with('.')
        {
            continue;
        }
        candidates.push(path);
    }
    if candidates.len() == 1 {
        Ok(Some(candidates.remove(0)))
    } else {
        Ok(None)
    }
}

fn detect_workspace_layout_assets(
    ws: &Workspace,
    staged_dir: &Path,
    name_override: Option<&str>,
) -> Result<Vec<StagedAsset>, PeracError> {
    enum RawDetected {
        Skill(PathBuf, String),
        Agent(PathBuf, String),
        Mcp(PathBuf, String),
        Plugin(PathBuf, String),
    }

    let mut raw_items = Vec::new();

    if staged_dir.join("skills").is_dir() {
        let mut entries: Vec<_> =
            fs::read_dir(staged_dir.join("skills"))?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if is_ignored_catalog_entry(&name) {
                continue;
            }
            let p = entry.path();
            if p.is_dir() && p.join("SKILL.md").is_file() {
                raw_items.push(RawDetected::Skill(p, name));
            }
        }
    }

    if staged_dir.join("agents").is_dir() {
        let mut entries: Vec<_> =
            fs::read_dir(staged_dir.join("agents"))?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if is_ignored_catalog_entry(&name) {
                continue;
            }
            let p = entry.path();
            if p.is_file()
                && let Some(stem) = name.strip_suffix(".md")
                && !stem.is_empty()
            {
                raw_items.push(RawDetected::Agent(p, stem.to_string()));
            }
        }
    }

    if staged_dir.join("mcp").is_dir() {
        let mut entries: Vec<_> =
            fs::read_dir(staged_dir.join("mcp"))?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if is_ignored_catalog_entry(&name) {
                continue;
            }
            let p = entry.path();
            if p.is_dir()
                && (p.join("mcp.json").is_file()
                    || p.join("package.json").is_file()
                    || p.join("Cargo.toml").is_file())
            {
                raw_items.push(RawDetected::Mcp(p, name));
            }
        }
    }

    if staged_dir.join("plugins").is_dir() {
        let mut entries: Vec<_> =
            fs::read_dir(staged_dir.join("plugins"))?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if is_ignored_catalog_entry(&name) {
                continue;
            }
            let p = entry.path();
            if p.is_dir() && p.join("plugin.json").is_file() {
                raw_items.push(RawDetected::Plugin(p, name));
            }
        }
    }

    if name_override.is_some() && raw_items.len() != 1 {
        return Err(PeracError::Validation(
            "--name override can only be used when importing a single asset".to_string(),
        ));
    }

    let mut out = Vec::new();
    for item in raw_items {
        match item {
            RawDetected::Skill(dir, name) => {
                out.push(build_skill_asset(
                    ws,
                    staged_dir,
                    &dir,
                    name_override,
                    Some(&name),
                )?);
            }
            RawDetected::Agent(file, name) => {
                out.push(build_agent_asset(
                    ws,
                    staged_dir,
                    &file,
                    name_override,
                    Some(&name),
                )?);
            }
            RawDetected::Mcp(dir, name) => {
                let mcp_json = dir.join("mcp.json");
                if mcp_json.is_file() {
                    out.extend(build_mcp_assets(
                        &dir,
                        &mcp_json,
                        name_override,
                        Some(&name),
                    )?);
                } else {
                    out.push(build_raw_mcp_dir_asset(&dir, name_override, &name)?);
                }
            }
            RawDetected::Plugin(dir, name) => {
                out.push(build_plugin_asset(&dir, name_override, Some(&name))?);
            }
        }
    }
    Ok(out)
}

fn is_ignored_catalog_entry(name: &str) -> bool {
    name.starts_with('_') || name.starts_with('.') || name == "README.md"
}

fn build_skill_asset(
    ws: &Workspace,
    staged_root: &Path,
    skill_dir: &Path,
    name_override: Option<&str>,
    default_name: Option<&str>,
) -> Result<StagedAsset, PeracError> {
    let skill_md_path = skill_dir.join("SKILL.md");
    let raw_md = fs::read_to_string(&skill_md_path).map_err(|err| {
        PeracError::Validation(format!("failed to read SKILL.md as UTF-8: {err}"))
    })?;
    let fm = parse_frontmatter(&raw_md);
    let fm_name = fm
        .as_ref()
        .and_then(|m| m.get("name"))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    let mut notes = Vec::new();
    let raw_name = name_override
        .or(fm_name)
        .or(default_name)
        .unwrap_or("imported-skill");
    let orig_name_for_eval = fm_name.or(default_name).unwrap_or(raw_name);
    let slug = resolve_slug(raw_name, "imported-skill", &mut notes);

    let bundled_eval =
        find_bundled_eval_task(ws, staged_root, AssetType::Skill, orig_name_for_eval, &slug);
    let has_eval = bundled_eval.is_some() || workspace_has_eval_task(ws, AssetType::Skill, &slug);

    let norm = normalize_markdown_asset(&raw_md, &slug, has_eval, &mut notes);
    let entries = collect_safe_tree(skill_dir, &[".git"])?;
    let mut files = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.rel_path == "SKILL.md" {
            files.push(StagedFile {
                rel_path: entry.rel_path,
                bytes: norm.content.as_bytes().to_vec(),
            });
        } else {
            let bytes = fs::read(&entry.src_path)?;
            files.push(StagedFile {
                rel_path: entry.rel_path,
                bytes,
            });
        }
    }

    let token_delta = text::estimate_tokens(&format!("{slug}: {}", norm.description));
    Ok(StagedAsset {
        asset_type: AssetType::Skill,
        target_path: Catalog::path_of(AssetType::Skill, &slug),
        name: slug,
        description: norm.description,
        harnesses_cell: "—".to_string(),
        files,
        normalized_notes: notes,
        token_delta,
        bundled_eval_task: bundled_eval,
    })
}

fn build_agent_asset(
    ws: &Workspace,
    staged_root: &Path,
    agent_file: &Path,
    name_override: Option<&str>,
    default_name: Option<&str>,
) -> Result<StagedAsset, PeracError> {
    let raw_md = fs::read_to_string(agent_file).map_err(|err| {
        PeracError::Validation(format!(
            "failed to read agent markdown \"{}\" as UTF-8: {err}",
            agent_file.display()
        ))
    })?;
    let fm = parse_frontmatter(&raw_md);
    let fm_name = fm
        .as_ref()
        .and_then(|m| m.get("name"))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    let mut notes = Vec::new();
    let file_stem = agent_file.file_stem().and_then(|s| s.to_str());
    let raw_name = name_override
        .or(fm_name)
        .or(default_name)
        .or(file_stem)
        .unwrap_or("imported-agent");
    let orig_name_for_eval = fm_name.or(default_name).or(file_stem).unwrap_or(raw_name);
    let slug = resolve_slug(raw_name, "imported-agent", &mut notes);

    let bundled_eval =
        find_bundled_eval_task(ws, staged_root, AssetType::Agent, orig_name_for_eval, &slug);
    let has_eval = bundled_eval.is_some() || workspace_has_eval_task(ws, AssetType::Agent, &slug);

    let norm = normalize_markdown_asset(&raw_md, &slug, has_eval, &mut notes);
    let token_delta = text::estimate_tokens(&format!("{slug}: {}", norm.description));

    Ok(StagedAsset {
        asset_type: AssetType::Agent,
        target_path: Catalog::path_of(AssetType::Agent, &slug),
        files: vec![StagedFile {
            rel_path: format!("{slug}.md"),
            bytes: norm.content.into_bytes(),
        }],
        name: slug,
        description: norm.description,
        harnesses_cell: "—".to_string(),
        normalized_notes: notes,
        token_delta,
        bundled_eval_task: bundled_eval,
    })
}

fn build_plugin_asset(
    plugin_dir: &Path,
    name_override: Option<&str>,
    default_name: Option<&str>,
) -> Result<StagedAsset, PeracError> {
    let manifest_path = plugin_dir.join("plugin.json");
    let raw_json = fs::read_to_string(&manifest_path).map_err(|err| {
        PeracError::Validation(format!("failed to read plugin.json as UTF-8: {err}"))
    })?;
    let val: Value = serde_json::from_str(&raw_json)
        .map_err(|err| PeracError::Validation(format!("plugin.json is invalid JSON ({err})")))?;
    let obj = val.as_object().ok_or_else(|| {
        PeracError::Validation("plugin.json must contain a JSON object".to_string())
    })?;

    let mut notes = Vec::new();
    let manifest_name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_name = name_override
        .or(manifest_name)
        .or(default_name)
        .unwrap_or("imported-plugin");
    let slug = resolve_slug(raw_name, "imported-plugin", &mut notes);

    let (normalized_json, desc, harnesses_cell) =
        normalize_plugin_json(&raw_json, &slug, &mut notes)?;

    let entries = collect_safe_tree(plugin_dir, &[".git"])?;
    let mut files = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.rel_path == "plugin.json" {
            files.push(StagedFile {
                rel_path: entry.rel_path,
                bytes: normalized_json.as_bytes().to_vec(),
            });
        } else {
            let bytes = fs::read(&entry.src_path)?;
            files.push(StagedFile {
                rel_path: entry.rel_path,
                bytes,
            });
        }
    }

    Ok(StagedAsset {
        asset_type: AssetType::Plugin,
        target_path: Catalog::path_of(AssetType::Plugin, &slug),
        name: slug,
        description: desc,
        harnesses_cell,
        files,
        normalized_notes: notes,
        token_delta: 0,
        bundled_eval_task: None,
    })
}

fn normalize_plugin_json(
    raw_json: &str,
    slug: &str,
    notes: &mut Vec<String>,
) -> Result<(String, String, String), PeracError> {
    let mut val: Value = serde_json::from_str(raw_json)
        .map_err(|err| PeracError::Validation(format!("plugin.json is invalid JSON ({err})")))?;
    let obj = val.as_object_mut().ok_or_else(|| {
        PeracError::Validation("plugin.json must contain a JSON object".to_string())
    })?;

    let orig_name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if orig_name != slug {
        obj.insert("name".to_string(), Value::String(slug.to_string()));
        notes.push(format!("aligned plugin.json name to \"{slug}\""));
    }

    let missing_version = obj
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .is_none_or(str::is_empty);
    if missing_version {
        obj.insert("version".to_string(), Value::String("0.1.0".to_string()));
        notes.push("added default plugin.json version \"0.1.0\"".to_string());
    }

    let desc = obj
        .get("description")
        .and_then(Value::as_str)
        .map(normalize_ws)
        .unwrap_or_default();
    if !desc.is_empty() {
        obj.insert("description".to_string(), Value::String(desc.clone()));
    }

    let mut valid_harnesses = Vec::new();
    if let Some(arr) = obj.get("harnesses").and_then(Value::as_array) {
        for item in arr {
            if let Some(s) = item.as_str() {
                let lower = s.trim().to_ascii_lowercase();
                if HARNESS_NAMES.contains(&lower.as_str()) && !valid_harnesses.contains(&lower) {
                    valid_harnesses.push(lower);
                }
            }
        }
    }
    let harnesses_cell = if valid_harnesses.is_empty() {
        "—".to_string()
    } else {
        valid_harnesses.join(", ")
    };

    let mut rendered = serde_json::to_string_pretty(&val)?;
    rendered.push('\n');
    Ok((rendered, desc, harnesses_cell))
}

fn build_mcp_assets(
    mcp_dir: &Path,
    mcp_json_path: &Path,
    name_override: Option<&str>,
    default_name: Option<&str>,
) -> Result<Vec<StagedAsset>, PeracError> {
    let raw_json = fs::read_to_string(mcp_json_path).map_err(|err| {
        PeracError::Validation(format!("failed to read mcp.json as UTF-8: {err}"))
    })?;
    let val: Value = serde_json::from_str(&raw_json)
        .map_err(|err| PeracError::Validation(format!("mcp.json is invalid JSON ({err})")))?;
    let obj = val
        .as_object()
        .ok_or_else(|| PeracError::Validation("mcp.json must contain a JSON object".to_string()))?;

    let sibling_entries: Vec<StagedFile> = collect_safe_tree(mcp_dir, &[".git"])?
        .into_iter()
        .filter(|e| {
            e.rel_path != "mcp.json"
                && e.rel_path
                    != mcp_json_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
        })
        .map(|e| {
            let bytes = fs::read(&e.src_path)?;
            Ok(StagedFile {
                rel_path: e.rel_path,
                bytes,
            })
        })
        .collect::<Result<Vec<_>, PeracError>>()?;

    let servers_map = obj
        .get("mcpServers")
        .or_else(|| obj.get("servers"))
        .and_then(Value::as_object);

    if let Some(map) = servers_map {
        if map.is_empty() {
            return Err(PeracError::Validation(
                "mcp.json contains an empty mcpServers object".to_string(),
            ));
        }
        if name_override.is_some() && map.len() != 1 {
            return Err(PeracError::Validation(
                "--name override can only be used when importing a single MCP server".to_string(),
            ));
        }

        let include_siblings = map.len() == 1;
        let mut out = Vec::with_capacity(map.len());
        for (server_name, entry_val) in map {
            let mut notes = Vec::new();
            let raw_name = name_override.unwrap_or(server_name);
            let slug = resolve_slug(raw_name, "imported-mcp", &mut notes);
            let (canonical_json, maybe_desc) =
                canonicalize_mcp_entry(&slug, "mcp.json", entry_val)?;
            notes.push(format!(
                "normalized mcpServers.{server_name} into canonical mcp/{slug}/mcp.json"
            ));

            let mut files = vec![StagedFile {
                rel_path: "mcp.json".to_string(),
                bytes: canonical_json.into_bytes(),
            }];
            if include_siblings {
                for sib in &sibling_entries {
                    files.push(StagedFile {
                        rel_path: sib.rel_path.clone(),
                        bytes: sib.bytes.clone(),
                    });
                }
            }

            out.push(StagedAsset {
                asset_type: AssetType::Mcp,
                target_path: Catalog::path_of(AssetType::Mcp, &slug),
                description: maybe_desc.unwrap_or_else(|| format!("MCP server {slug}")),
                name: slug,
                harnesses_cell: "—".to_string(),
                files,
                normalized_notes: notes,
                token_delta: 0,
                bundled_eval_task: None,
            });
        }
        return Ok(out);
    }

    let mut notes = Vec::new();
    let raw_name = name_override.or(default_name).unwrap_or("imported-mcp");
    let slug = resolve_slug(raw_name, "imported-mcp", &mut notes);
    let (canonical_json, maybe_desc) = canonicalize_single_mcp_json(&slug, &raw_json, &mut notes)?;

    let mut files = vec![StagedFile {
        rel_path: "mcp.json".to_string(),
        bytes: canonical_json.into_bytes(),
    }];
    files.extend(sibling_entries);

    Ok(vec![StagedAsset {
        asset_type: AssetType::Mcp,
        target_path: Catalog::path_of(AssetType::Mcp, &slug),
        description: maybe_desc.unwrap_or_else(|| format!("MCP server {slug}")),
        name: slug,
        harnesses_cell: "—".to_string(),
        files,
        normalized_notes: notes,
        token_delta: 0,
        bundled_eval_task: None,
    }])
}

fn build_raw_mcp_dir_asset(
    mcp_dir: &Path,
    name_override: Option<&str>,
    default_name: &str,
) -> Result<StagedAsset, PeracError> {
    let mut notes = Vec::new();
    let raw_name = name_override.unwrap_or(default_name);
    let slug = resolve_slug(raw_name, "imported-mcp", &mut notes);
    let entries = collect_safe_tree(mcp_dir, &[".git"])?;
    let mut files = Vec::with_capacity(entries.len());
    let mut desc = format!("MCP server {slug}");

    for entry in entries {
        let bytes = fs::read(&entry.src_path)?;
        if entry.rel_path == "package.json"
            && let Ok(text) = std::str::from_utf8(&bytes)
            && let Ok(val) = serde_json::from_str::<Value>(text)
            && let Some(d) = val.get("description").and_then(Value::as_str)
            && !d.trim().is_empty()
        {
            desc = normalize_ws(d);
        }
        files.push(StagedFile {
            rel_path: entry.rel_path,
            bytes,
        });
    }

    Ok(StagedAsset {
        asset_type: AssetType::Mcp,
        target_path: Catalog::path_of(AssetType::Mcp, &slug),
        name: slug,
        description: desc,
        harnesses_cell: "—".to_string(),
        files,
        normalized_notes: notes,
        token_delta: 0,
        bundled_eval_task: None,
    })
}

fn canonicalize_single_mcp_json(
    slug: &str,
    raw_json: &str,
    notes: &mut Vec<String>,
) -> Result<(String, Option<String>), PeracError> {
    let val: Value = serde_json::from_str(raw_json)
        .map_err(|err| PeracError::Validation(format!("mcp.json is invalid JSON ({err})")))?;
    let obj = val
        .as_object()
        .ok_or_else(|| PeracError::Validation("mcp.json must contain a JSON object".to_string()))?;

    if let Some(map) = obj
        .get("mcpServers")
        .or_else(|| obj.get("servers"))
        .and_then(Value::as_object)
    {
        if map.len() != 1 {
            return Err(PeracError::Validation(
                "single mcp.json asset must define exactly one MCP server".to_string(),
            ));
        }
        let (server_name, entry_val) = map.iter().next().expect("single entry");
        let res = canonicalize_mcp_entry(slug, "mcp.json", entry_val)?;
        notes.push(format!(
            "normalized mcpServers.{server_name} into canonical mcp/{slug}/mcp.json"
        ));
        return Ok(res);
    }

    let had_canonical_keys = obj.contains_key("command")
        && obj.contains_key("args")
        && obj.contains_key("env")
        && obj.keys().all(|k| {
            matches!(
                k.as_str(),
                "command" | "args" | "env" | "description" | "audit-allow"
            )
        });

    let res = canonicalize_mcp_entry(slug, "mcp.json", &val)?;
    if !had_canonical_keys {
        notes.push("normalized mcp.json into canonical {command, args, env} schema".to_string());
    }
    Ok(res)
}

fn canonicalize_mcp_entry(
    slug: &str,
    rel_path: &str,
    val: &Value,
) -> Result<(String, Option<String>), PeracError> {
    let spec = parse_mcp_manifest_value(slug, rel_path, val)
        .map_err(|problems| PeracError::Validation(problems.join("; ")))?;

    let mut out = Map::new();
    out.insert("command".to_string(), Value::String(spec.command));
    out.insert(
        "args".to_string(),
        Value::Array(spec.args.into_iter().map(Value::String).collect()),
    );
    let env_map: Map<String, Value> = spec
        .env
        .into_iter()
        .map(|(k, v)| (k, Value::String(v)))
        .collect();
    out.insert("env".to_string(), Value::Object(env_map));

    let desc = val
        .get("description")
        .and_then(Value::as_str)
        .map(normalize_ws)
        .filter(|s| !s.is_empty());
    if let Some(ref d) = desc {
        out.insert("description".to_string(), Value::String(d.clone()));
    }
    if let Some(waiver) = val.get("audit-allow") {
        out.insert("audit-allow".to_string(), waiver.clone());
    }

    let mut rendered = serde_json::to_string_pretty(&Value::Object(out))?;
    rendered.push('\n');
    Ok((rendered, desc))
}

fn resolve_slug(raw_name: &str, fallback: &str, notes: &mut Vec<String>) -> String {
    let slug = slugify_kebab(raw_name, fallback);
    if slug != raw_name.trim() {
        notes.push(format!(
            "slugified name \"{}\" -> \"{slug}\"",
            raw_name.trim()
        ));
    }
    slug
}

fn slugify_kebab(raw: &str, fallback: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = true;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() || !Catalog::is_valid_name(&out) {
        fallback.to_string()
    } else {
        out
    }
}

struct NormalizedMarkdown {
    content: String,
    description: String,
}

fn normalize_markdown_asset(
    raw: &str,
    slug: &str,
    has_eval_task: bool,
    notes: &mut Vec<String>,
) -> NormalizedMarkdown {
    let eol = if raw.contains("\r\n") { "\r\n" } else { "\n" };
    let normalized = raw.replace("\r\n", "\n");
    let (bom, stripped) = match normalized.strip_prefix('\u{FEFF}') {
        Some(rest) => ("\u{FEFF}", rest),
        None => ("", normalized.as_str()),
    };

    let parsed_fm = parse_frontmatter(raw);
    let (has_fm_block, fm_lines, body_lines) = split_frontmatter_lines(stripped);

    let orig_name = parsed_fm
        .as_ref()
        .and_then(|m| m.get("name"))
        .map(|s| s.trim())
        .unwrap_or("");
    let orig_desc = parsed_fm
        .as_ref()
        .and_then(|m| m.get("description"))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let has_evals_none = parsed_fm
        .as_ref()
        .and_then(|m| m.get("evals"))
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("none"));

    let mut desc_changed = false;
    let final_desc = match orig_desc {
        Some(existing) => {
            let clean = normalize_ws(existing);
            if starts_with_use_when(&clean) {
                if clean != existing {
                    desc_changed = true;
                }
                clean
            } else {
                desc_changed = true;
                let normalized_desc = format!("Use when {}", lowercase_initial_word(&clean));
                notes.push(format!(
                    "normalized description to start with \"Use when\": \"{normalized_desc}\""
                ));
                normalized_desc
            }
        }
        None => {
            desc_changed = true;
            let body_str = body_lines.join("\n");
            let prose = extract_first_prose_sentence(&body_str);
            let normalized_desc = if let Some(sentence) = prose {
                if starts_with_use_when(&sentence) {
                    sentence
                } else {
                    format!("Use when {}", lowercase_initial_word(&sentence))
                }
            } else {
                format!("Use when working with {}", slug.replace('-', " "))
            };
            notes.push(format!(
                "added description starting with \"Use when\": \"{normalized_desc}\""
            ));
            normalized_desc
        }
    };

    let need_name_update = orig_name != slug;
    if need_name_update && orig_name.is_empty() {
        notes.push(format!("added frontmatter name: {slug}"));
    } else if need_name_update && !notes.iter().any(|n| n.starts_with("slugified name")) {
        notes.push(format!(
            "aligned frontmatter name \"{orig_name}\" -> \"{slug}\""
        ));
    }

    let need_evals_none = !has_eval_task && !has_evals_none;
    if need_evals_none {
        notes.push("injected evals: none (no eval task bundled)".to_string());
    }

    let rebuilt = if has_fm_block {
        let mut updated_fm = Vec::with_capacity(fm_lines.len() + 3);
        let mut wrote_name = false;
        let mut wrote_desc = false;
        let mut wrote_evals = false;

        for line in fm_lines {
            if let Some((key, _)) = line.split_once(':') {
                match key {
                    "name" => {
                        updated_fm.push(format!("name: {slug}"));
                        wrote_name = true;
                        continue;
                    }
                    "description" => {
                        if desc_changed {
                            updated_fm.push(format!("description: {final_desc}"));
                        } else {
                            updated_fm.push(line);
                        }
                        wrote_desc = true;
                        continue;
                    }
                    "evals" if need_evals_none => {
                        updated_fm.push("evals: none".to_string());
                        wrote_evals = true;
                        continue;
                    }
                    _ => {}
                }
            }
            updated_fm.push(line);
        }

        if !wrote_name {
            updated_fm.insert(0, format!("name: {slug}"));
        }
        if !wrote_desc {
            let insert_pos = updated_fm
                .iter()
                .position(|l| l.starts_with("name:"))
                .map(|i| i + 1)
                .unwrap_or(0);
            updated_fm.insert(insert_pos, format!("description: {final_desc}"));
        }
        if need_evals_none && !wrote_evals {
            updated_fm.push("evals: none".to_string());
        }

        let mut all_lines = Vec::with_capacity(updated_fm.len() + body_lines.len() + 2);
        all_lines.push("---".to_string());
        all_lines.extend(updated_fm);
        all_lines.push("---".to_string());
        all_lines.extend(body_lines);
        all_lines.join(eol)
    } else {
        let mut fm_block = vec![
            "---".to_string(),
            format!("name: {slug}"),
            format!("description: {final_desc}"),
        ];
        if need_evals_none {
            fm_block.push("evals: none".to_string());
        }
        fm_block.push("---".to_string());
        if !body_lines.is_empty() && !body_lines[0].is_empty() {
            fm_block.push(String::new());
        }
        fm_block.extend(body_lines);
        fm_block.join(eol)
    };

    NormalizedMarkdown {
        content: format!("{bom}{rebuilt}"),
        description: final_desc,
    }
}

fn split_frontmatter_lines(text: &str) -> (bool, Vec<String>, Vec<String>) {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.first().copied() != Some("---") {
        return (
            false,
            Vec::new(),
            lines.into_iter().map(str::to_string).collect(),
        );
    }
    let Some(close_idx) = lines
        .iter()
        .skip(1)
        .position(|l| *l == "---")
        .map(|i| i + 1)
    else {
        return (
            false,
            Vec::new(),
            lines.into_iter().map(str::to_string).collect(),
        );
    };

    let fm_lines = lines[1..close_idx]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let body_lines = lines[close_idx + 1..]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    (true, fm_lines, body_lines)
}

fn starts_with_use_when(desc: &str) -> bool {
    let prefix: String = desc.chars().take(8).collect();
    if !prefix.eq_ignore_ascii_case("use when") {
        return false;
    }
    let rest = desc.get(prefix.len()..).unwrap_or("");
    rest.is_empty()
        || rest.starts_with(char::is_whitespace)
        || rest.starts_with([':', '-', '—', ','])
}

fn lowercase_initial_word(s: &str) -> String {
    let trimmed = s.trim();
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let rest = chars.as_str();
    let second_is_upper = rest.chars().next().is_some_and(|c| c.is_ascii_uppercase());
    if first.is_ascii_uppercase() && !second_is_upper {
        let mut out = first.to_ascii_lowercase().to_string();
        out.push_str(rest);
        out
    } else {
        trimmed.to_string()
    }
}

fn extract_first_prose_sentence(body: &str) -> Option<String> {
    let mut in_fence = false;
    let mut paragraph = Vec::new();
    let mut heading_fallback: Option<String> = None;

    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        if trimmed.is_empty() {
            if !paragraph.is_empty() {
                break;
            }
            continue;
        }
        if trimmed.starts_with("<!--") {
            continue;
        }
        if trimmed.starts_with('#') {
            if heading_fallback.is_none() {
                let h = trimmed.trim_start_matches('#').trim();
                if !h.is_empty() {
                    heading_fallback = Some(h.to_string());
                }
            }
            if !paragraph.is_empty() {
                break;
            }
            continue;
        }
        let cleaned = trimmed
            .trim_start_matches(['-', '*', '>', ' '])
            .replace('`', "");
        if !cleaned.is_empty() {
            paragraph.push(cleaned);
        }
    }

    let joined = if !paragraph.is_empty() {
        normalize_ws(&paragraph.join(" "))
    } else {
        heading_fallback?
    };

    let sentence = joined
        .split_once(". ")
        .map(|(head, _)| format!("{head}."))
        .unwrap_or(joined);
    let chars: Vec<char> = sentence.chars().collect();
    if chars.len() > 160 {
        let clipped: String = chars[..157].iter().collect();
        Some(format!("{}...", clipped.trim_end()))
    } else if sentence.is_empty() {
        None
    } else {
        Some(sentence)
    }
}

fn normalize_ws(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn workspace_has_eval_task(ws: &Workspace, asset_type: AssetType, slug: &str) -> bool {
    let target_asset = format!("{}/{slug}", asset_type.dir_name());
    for subdir in ["evals/tasks", "evals/results"] {
        let Ok(dir) = ws.confine(subdir) else {
            continue;
        };
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&path)
                && let Some(fm) = parse_frontmatter(&raw)
                && fm.get("asset").is_some_and(|a| a.trim() == target_asset)
            {
                return true;
            }
        }
    }
    false
}

fn find_bundled_eval_task(
    ws: &Workspace,
    staged_root: &Path,
    asset_type: AssetType,
    orig_name: &str,
    slug: &str,
) -> Option<(String, String)> {
    let tasks_dir = staged_root.join("evals").join("tasks");
    if !tasks_dir.is_dir() {
        return None;
    }
    let orig_ref = format!("{}/{orig_name}", asset_type.dir_name());
    let slug_ref = format!("{}/{slug}", asset_type.dir_name());

    let mut entries: Vec<_> = fs::read_dir(&tasks_dir).ok()?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            continue;
        };
        if !path.is_file() || !name_str.ends_with(".md") || name_str.starts_with('_') {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Some(fm) = parse_frontmatter(&raw) else {
            continue;
        };
        let Some(asset_val) = fm.get("asset").map(|s| s.trim()) else {
            continue;
        };
        if asset_val != orig_ref && asset_val != slug_ref {
            continue;
        }
        let target_rel = format!("evals/tasks/{name_str}");
        if ws
            .confine(&target_rel)
            .is_ok_and(|p| fs::symlink_metadata(&p).is_ok())
        {
            return None;
        }
        let rewritten = if asset_val != slug_ref {
            rewrite_eval_task_asset(&raw, &slug_ref)
        } else {
            raw
        };
        return Some((target_rel, rewritten));
    }
    None
}

fn rewrite_eval_task_asset(raw: &str, slug_ref: &str) -> String {
    let eol = if raw.contains("\r\n") { "\r\n" } else { "\n" };
    let normalized = raw.replace("\r\n", "\n");
    let (has_fm, fm_lines, body_lines) = split_frontmatter_lines(&normalized);
    if !has_fm {
        return raw.to_string();
    }
    let mut updated = Vec::with_capacity(fm_lines.len() + 2);
    updated.push("---".to_string());
    for line in fm_lines {
        if let Some((key, _)) = line.split_once(':')
            && key == "asset"
        {
            updated.push(format!("asset: {slug_ref}"));
        } else {
            updated.push(line);
        }
    }
    updated.push("---".to_string());
    updated.extend(body_lines);
    updated.join(eol)
}

fn ensure_unique_targets(candidates: &[StagedAsset]) -> Result<(), PeracError> {
    let mut seen = HashSet::new();
    for cand in candidates {
        if !seen.insert(cand.target_path.clone()) {
            return Err(PeracError::Validation(format!(
                "import source defines multiple assets resolving to \"{}\"",
                cand.target_path
            )));
        }
    }
    Ok(())
}

#[allow(clippy::type_complexity)]
fn simulate_impact(
    ws: &Workspace,
    candidates: &[StagedAsset],
) -> Result<(Vec<Collision>, Option<f64>, Option<f64>, Vec<String>), PeracError> {
    let existing_all = budget::measure(ws);
    let existing_active = budget::carried(&existing_all);
    let baseline_collisions = budget::collisions(&existing_active, COLLISION_THRESHOLD);

    let baseline_pairs: BTreeSet<(String, String)> = baseline_collisions
        .iter()
        .map(|c| canonical_pair(&c.a, &c.b))
        .collect();

    let candidate_items: Vec<BudgetItem> = candidates
        .iter()
        .filter(|c| matches!(c.asset_type, AssetType::Skill | AssetType::Agent))
        .map(|c| BudgetItem {
            path: c.target_path.clone(),
            asset_type: c.asset_type,
            name: c.name.clone(),
            tokens: c.token_delta,
            status: Status::Trial,
            description: c.description.clone(),
        })
        .collect();

    let candidate_paths: HashSet<&str> = candidate_items.iter().map(|i| i.path.as_str()).collect();
    let mut combined: Vec<BudgetItem> = existing_active
        .iter()
        .filter(|item| !candidate_paths.contains(item.path.as_str()))
        .cloned()
        .collect();
    combined.extend(candidate_items);

    let new_collisions: Vec<Collision> = budget::collisions(&combined, COLLISION_THRESHOLD)
        .into_iter()
        .filter(|c| !baseline_pairs.contains(&canonical_pair(&c.a, &c.b)))
        .collect();

    let mut warnings = Vec::new();
    if !new_collisions.is_empty() {
        warnings.push(format!(
            "simulated {} new description overlap(s) >= {:.2}",
            new_collisions.len(),
            COLLISION_THRESHOLD
        ));
    }

    let route_suite = route::load_cases(ws);
    let (route_before, route_after) = if route_suite.cases.is_empty() {
        (None, None)
    } else {
        let before_cands = route::candidates_from_budget_items(&existing_active);
        let after_cands = route::candidates_from_budget_items(&combined);
        let before_rep = route::run_lexical_with_candidates(&route_suite, &before_cands);
        let after_rep = route::run_lexical_with_candidates(&route_suite, &after_cands);
        if after_rep.accuracy + 1e-9 < before_rep.accuracy {
            warnings.push(format!(
                "simulated lexical routing accuracy dropped from {:.1}% to {:.1}%",
                before_rep.accuracy * 100.0,
                after_rep.accuracy * 100.0
            ));
        }
        (Some(before_rep.accuracy), Some(after_rep.accuracy))
    };

    Ok((new_collisions, route_before, route_after, warnings))
}

fn canonical_pair(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_string(), b.to_string())
    } else {
        (b.to_string(), a.to_string())
    }
}

fn apply_candidates(ws: &Workspace, candidates: &mut [StagedAsset]) -> Result<(), PeracError> {
    // 1. Pre-flight conflict & confinement checks before touching any workspace file.
    let index_abs = ws.confine("INDEX.md")?;
    let orig_index = if index_abs.exists() {
        Some(fs::read_to_string(&index_abs)?)
    } else {
        None
    };
    let mut table = match orig_index.as_deref() {
        Some(raw) => IndexTable::parse(raw),
        None => IndexTable::parse(EMPTY_INDEX_MD),
    };

    for cand in candidates.iter() {
        let _cat_dir = ws.confine(cand.asset_type.dir_name())?;
        let target_abs = ws.confine(&cand.target_path)?;
        if fs::symlink_metadata(&target_abs).is_ok() {
            return Err(PeracError::Validation(format!(
                "{} already exists",
                cand.target_path
            )));
        }
        if table.has_path(&cand.target_path) {
            return Err(PeracError::Validation(format!(
                "INDEX.md already contains a row for {}",
                cand.target_path
            )));
        }
        if cand.asset_type != AssetType::Agent {
            for file in &cand.files {
                validate_pack_rel_path(&file.rel_path)?;
                let _ = ws.confine(&format!("{}/{}", cand.target_path, file.rel_path))?;
            }
        }
        if let Some((ref eval_rel, _)) = cand.bundled_eval_task {
            let eval_abs = ws.confine(eval_rel)?;
            if fs::symlink_metadata(&eval_abs).is_ok() {
                return Err(PeracError::Validation(format!("{eval_rel} already exists")));
            }
        }
    }

    // 2. Write files under rollback protection.
    let mut guard = RollbackGuard::new();

    for cand in candidates.iter() {
        let cat_abs = ws.confine(cand.asset_type.dir_name())?;
        if !cat_abs.exists() {
            fs::create_dir_all(&cat_abs)?;
            guard.created_parent_dirs.push(cat_abs);
        }

        if cand.asset_type == AssetType::Agent {
            let agent_abs = ws.confine(&cand.target_path)?;
            let content = cand
                .files
                .first()
                .map(|f| f.bytes.as_slice())
                .unwrap_or_default();
            fs::write(&agent_abs, content)?;
            guard.created_files.push(agent_abs);
        } else {
            let asset_abs = ws.confine(&cand.target_path)?;
            fs::create_dir_all(&asset_abs)?;
            guard.created_asset_dirs.push(asset_abs);

            for file in &cand.files {
                let dest_abs = ws.confine(&format!("{}/{}", cand.target_path, file.rel_path))?;
                if let Some(parent) = dest_abs.parent()
                    && !parent.exists()
                {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&dest_abs, &file.bytes)?;
            }
        }

        if let Some((ref eval_rel, ref eval_content)) = cand.bundled_eval_task {
            let evals_dir = ws.confine("evals")?;
            if !evals_dir.exists() {
                fs::create_dir_all(&evals_dir)?;
                guard.created_parent_dirs.push(evals_dir);
            }
            let tasks_dir = ws.confine("evals/tasks")?;
            if !tasks_dir.exists() {
                fs::create_dir_all(&tasks_dir)?;
                guard.created_parent_dirs.push(tasks_dir);
            }
            let eval_abs = ws.confine(eval_rel)?;
            fs::write(&eval_abs, eval_content.as_bytes())?;
            guard.created_files.push(eval_abs);
        }

        let added = table.append_row(IndexRow {
            asset_type: cand.asset_type.as_str().to_string(),
            name: cand.name.clone(),
            path: cand.target_path.clone(),
            description: cand.description.clone(),
            harnesses: cand.harnesses_cell.clone(),
            status: Status::Trial,
        });
        if !added {
            return Err(PeracError::Validation(format!(
                "INDEX.md already contains a row for {}",
                cand.target_path
            )));
        }
    }

    guard.restores.push((index_abs, orig_index));
    table.save(ws)?;
    guard.commit();
    Ok(())
}
