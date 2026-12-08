use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::link_state::{is_link_or_junction, normalize_link_target, path_starts_with};
use crate::starter::EMPTY_INDEX_MD;
use crate::{
    AssetType, Catalog, HARNESS_NAMES, IndexRow, IndexTable, PeracError, Status, Workspace,
};

const MAX_COPY_DEPTH: usize = 64;

/// Discovered plugin bundle manifest (`plugins/<name>/plugin.json`) and validation state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginBundle {
    pub name: String,
    pub version: String,
    pub description: String,
    pub path: String,
    pub harnesses: Vec<String>,
    pub skills: Vec<String>,
    pub agents: Vec<String>,
    pub mcp: Vec<String>,
    pub status: Status,
    pub valid: bool,
    pub missing_entries: Vec<String>,
}

/// Lists all plugin bundles discovered under `plugins/`, validating manifests and entries, sorted by name.
pub fn list(ws: &Workspace) -> Vec<PluginBundle> {
    let table = IndexTable::load(ws).ok();
    let mut bundles = Vec::new();

    for name in Catalog::names(ws, AssetType::Plugin) {
        let bundle = match parse_bundle(ws, &name, table.as_ref()) {
            Ok(b) => b,
            Err(_) => {
                let path = Catalog::path_of(AssetType::Plugin, &name);
                let status = table
                    .as_ref()
                    .and_then(|t| t.status_for(&path))
                    .unwrap_or(Status::Active);
                PluginBundle {
                    name: name.clone(),
                    version: String::new(),
                    description: String::new(),
                    path,
                    harnesses: Vec::new(),
                    skills: Vec::new(),
                    agents: Vec::new(),
                    mcp: Vec::new(),
                    status,
                    valid: false,
                    missing_entries: vec![Catalog::entry_of(AssetType::Plugin, &name)],
                }
            }
        };
        bundles.push(bundle);
    }

    bundles.sort_by(|a, b| a.name.cmp(&b.name));
    bundles
}

/// Loads and validates a single plugin bundle by name (`plugins/<name>/plugin.json`).
pub fn get(ws: &Workspace, name: &str) -> Result<PluginBundle, PeracError> {
    if !Catalog::is_valid_name(name) {
        return Err(PeracError::Validation(format!(
            "invalid plugin name \"{name}\" — expected ^[a-z0-9][a-z0-9-]*$"
        )));
    }
    let table = IndexTable::load(ws).ok();
    parse_bundle(ws, name, table.as_ref())
}

/// Resolves and validates `(skill_names, agent_names, mcp_names)` referenced by plugin `name`.
///
/// Accepts both workspace paths (`"skills/foo"`, `"agents/bar.md"`, `"mcp/baz"`) and bare names
/// (`"foo"`, `"bar"`, `"baz"`), validating confinement and existence in [`Catalog`].
#[allow(clippy::type_complexity)]
pub fn resolve_asset_selection(
    ws: &Workspace,
    name: &str,
) -> Result<(Vec<String>, Vec<String>, Vec<String>), PeracError> {
    let bundle = get(ws, name)?;
    let mut problems = Vec::new();

    let skills = resolve_category_entries(ws, AssetType::Skill, &bundle.skills, &mut problems);
    let agents = resolve_category_entries(ws, AssetType::Agent, &bundle.agents, &mut problems);
    let mcp = resolve_category_entries(ws, AssetType::Mcp, &bundle.mcp, &mut problems);

    if !problems.is_empty() {
        return Err(PeracError::Validation(format!(
            "plugins/{name}/plugin.json references missing or invalid asset(s): {}",
            problems.join(", ")
        )));
    }
    if !bundle.valid {
        return Err(PeracError::Validation(format!(
            "plugins/{name}/plugin.json is invalid (check name, version, harnesses, or entries)"
        )));
    }

    Ok((skills, agents, mcp))
}

/// Installs a plugin bundle from `source_dir` into `plugins/<name>` with symlink-cycle/escape checks,
/// `INDEX.md` registration, and full rollback cleanup on any error.
pub fn install_from_dir(
    ws: &Workspace,
    source_dir: &Path,
    name_override: Option<&str>,
) -> Result<PluginBundle, PeracError> {
    if !source_dir.exists() || !source_dir.is_dir() {
        return Err(PeracError::Validation(format!(
            "plugin source \"{}\" does not exist or is not a directory",
            source_dir.display()
        )));
    }

    let canon_source = fs::canonicalize(source_dir)?;
    let entries = collect_safe_plugin_tree(&canon_source, source_dir)?;

    let has_manifest = entries
        .iter()
        .any(|e| matches!(e, SafeTreeEntry::File { rel_path, .. } if rel_path == "plugin.json"));
    if !has_manifest {
        return Err(PeracError::Validation(format!(
            "plugin source \"{}\" is missing plugin.json",
            source_dir.display()
        )));
    }

    let manifest_raw = fs::read_to_string(source_dir.join("plugin.json"))?;
    let mut manifest_val: Value = serde_json::from_str(&manifest_raw)
        .map_err(|err| PeracError::Validation(format!("plugin.json is not valid JSON ({err})")))?;
    let manifest_obj = manifest_val.as_object_mut().ok_or_else(|| {
        PeracError::Validation("plugin.json must contain a JSON object".to_string())
    })?;

    let manifest_name = manifest_obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            PeracError::Validation("plugin.json is missing a non-empty \"name\" field".to_string())
        })?
        .to_string();

    let final_name = match name_override {
        Some(ov) => {
            let trimmed = ov.trim();
            if !Catalog::is_valid_name(trimmed) {
                return Err(PeracError::Validation(format!(
                    "invalid plugin name \"{trimmed}\" — expected ^[a-z0-9][a-z0-9-]*$"
                )));
            }
            trimmed.to_string()
        }
        None => {
            if !Catalog::is_valid_name(&manifest_name) {
                return Err(PeracError::Validation(format!(
                    "invalid plugin name \"{manifest_name}\" in plugin.json — expected ^[a-z0-9][a-z0-9-]*$"
                )));
            }
            manifest_name.clone()
        }
    };

    let version = manifest_obj
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            PeracError::Validation(
                "plugin.json is missing a non-empty \"version\" field".to_string(),
            )
        })?
        .to_string();
    let _ = version;

    let description = manifest_obj
        .get("description")
        .and_then(Value::as_str)
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();

    let harnesses = parse_validated_harnesses(manifest_obj)?;
    for key in ["skills", "agents", "mcp"] {
        let _ = parse_string_array_strict(manifest_obj, key)?;
    }

    if final_name != manifest_name {
        manifest_obj.insert("name".to_string(), Value::String(final_name.clone()));
    }
    if let Some(desc_val) = manifest_obj.get_mut("description")
        && desc_val.is_string()
    {
        *desc_val = Value::String(description.clone());
    }

    let _plugins_root = ws.confine("plugins")?;
    let dest_rel = Catalog::path_of(AssetType::Plugin, &final_name);
    let dest_abs = ws.confine(&dest_rel)?;

    if fs::symlink_metadata(&dest_abs).is_ok() {
        return Err(PeracError::Validation(format!("{dest_rel} already exists")));
    }

    fs::create_dir_all(&dest_abs)?;

    let install_result = (|| -> Result<PluginBundle, PeracError> {
        for entry in &entries {
            match entry {
                SafeTreeEntry::Dir { rel_path } => {
                    let target_dir = ws.confine(&format!("{dest_rel}/{rel_path}"))?;
                    fs::create_dir_all(target_dir)?;
                }
                SafeTreeEntry::File { rel_path, src_path } => {
                    let target_file = ws.confine(&format!("{dest_rel}/{rel_path}"))?;
                    if let Some(parent) = target_file.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::copy(src_path, &target_file)?;
                }
            }
        }

        if final_name != manifest_name {
            let mut rendered = serde_json::to_string_pretty(&manifest_val)?;
            rendered.push('\n');
            let dest_manifest = ws.confine(&Catalog::entry_of(AssetType::Plugin, &final_name))?;
            fs::write(dest_manifest, rendered)?;
        }

        let index_abs = ws.confine("INDEX.md")?;
        let mut table = if index_abs.exists() {
            IndexTable::load(ws)?
        } else {
            IndexTable::parse(EMPTY_INDEX_MD)
        };

        let harnesses_cell = if harnesses.is_empty() {
            "—".to_string()
        } else {
            harnesses.join(", ")
        };

        let appended = table.append_row(IndexRow {
            asset_type: AssetType::Plugin.as_str().to_string(),
            name: final_name.clone(),
            path: dest_rel.clone(),
            description,
            harnesses: harnesses_cell,
            status: Status::Active,
        });
        if !appended {
            return Err(PeracError::Validation(format!(
                "INDEX.md already contains a row for {dest_rel}"
            )));
        }

        table.save(ws)?;
        get(ws, &final_name)
    })();

    if install_result.is_err() {
        let _ = fs::remove_dir_all(&dest_abs);
    }

    install_result
}

fn parse_bundle(
    ws: &Workspace,
    folder_name: &str,
    table: Option<&IndexTable>,
) -> Result<PluginBundle, PeracError> {
    let bundle_path = Catalog::path_of(AssetType::Plugin, folder_name);
    let manifest_rel = Catalog::entry_of(AssetType::Plugin, folder_name);
    let manifest_abs = ws.confine(&manifest_rel)?;
    if !manifest_abs.is_file() {
        return Err(PeracError::Validation(format!(
            "{manifest_rel}: plugin.json does not exist"
        )));
    }

    let raw = fs::read_to_string(&manifest_abs)?;
    let val: Value = serde_json::from_str(&raw)
        .map_err(|err| PeracError::Validation(format!("{manifest_rel}: invalid JSON ({err})")))?;
    let obj = val
        .as_object()
        .ok_or_else(|| PeracError::Validation(format!("{manifest_rel}: expected JSON object")))?;

    let manifest_name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let version = obj
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let description = obj
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let mut valid =
        Catalog::is_valid_name(folder_name) && manifest_name == folder_name && !version.is_empty();
    let mut missing_entries = Vec::new();

    let harnesses = match parse_validated_harnesses(obj) {
        Ok(list) => list,
        Err(_) => {
            valid = false;
            extract_loose_strings(obj.get("harnesses"))
        }
    };

    let skills = parse_bundle_entries(
        ws,
        AssetType::Skill,
        obj,
        "skills",
        &mut valid,
        &mut missing_entries,
    );
    let agents = parse_bundle_entries(
        ws,
        AssetType::Agent,
        obj,
        "agents",
        &mut valid,
        &mut missing_entries,
    );
    let mcp = parse_bundle_entries(
        ws,
        AssetType::Mcp,
        obj,
        "mcp",
        &mut valid,
        &mut missing_entries,
    );

    let status = table
        .and_then(|t| t.status_for(&bundle_path))
        .unwrap_or(Status::Active);

    Ok(PluginBundle {
        name: folder_name.to_string(),
        version,
        description,
        path: bundle_path,
        harnesses,
        skills,
        agents,
        mcp,
        status,
        valid,
        missing_entries,
    })
}

fn parse_bundle_entries(
    ws: &Workspace,
    asset_type: AssetType,
    obj: &Map<String, Value>,
    key: &str,
    valid: &mut bool,
    missing_entries: &mut Vec<String>,
) -> Vec<String> {
    let entries = match parse_string_array_strict(obj, key) {
        Ok(list) => list,
        Err(_) => {
            *valid = false;
            missing_entries.push(format!("{key}: invalid array"));
            return extract_loose_strings(obj.get(key));
        }
    };

    for raw in &entries {
        if normalize_and_validate_entry(ws, asset_type, raw).is_none() {
            *valid = false;
            missing_entries.push(raw.clone());
        }
    }

    entries
}

fn resolve_category_entries(
    ws: &Workspace,
    asset_type: AssetType,
    entries: &[String],
    problems: &mut Vec<String>,
) -> Vec<String> {
    let mut resolved = BTreeSet::new();
    for raw in entries {
        match normalize_and_validate_entry(ws, asset_type, raw) {
            Some(name) => {
                resolved.insert(name);
            }
            None => problems.push(raw.clone()),
        }
    }
    resolved.into_iter().collect()
}

pub(crate) fn normalize_and_validate_entry(
    ws: &Workspace,
    asset_type: AssetType,
    raw: &str,
) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }

    let name: String = if trimmed.contains('/') || trimmed.contains('\\') {
        // Confine the raw path first so escaping symlinks or traversals never resolve.
        let confined = ws.confine(trimmed).ok()?;
        let normalized_rel = ws.rel(&confined);
        let expected_prefix = format!("{}/", asset_type.dir_name());
        let rest = normalized_rel.strip_prefix(&expected_prefix)?;
        if rest.contains('/') {
            return None;
        }
        match asset_type {
            AssetType::Agent => rest.strip_suffix(".md").unwrap_or(rest).to_string(),
            AssetType::Skill | AssetType::Mcp => rest.to_string(),
            AssetType::Plugin => return None,
        }
    } else {
        match asset_type {
            AssetType::Agent => trimmed.strip_suffix(".md").unwrap_or(trimmed).to_string(),
            AssetType::Skill | AssetType::Mcp => trimmed.to_string(),
            AssetType::Plugin => return None,
        }
    };

    if !Catalog::is_valid_name(&name) {
        return None;
    }

    let asset_path = Catalog::path_of(asset_type, &name);
    ws.confine(&asset_path).ok()?;
    if asset_type != AssetType::Mcp {
        let entry_rel = Catalog::entry_of(asset_type, &name);
        ws.confine(&entry_rel).ok()?;
    }

    Catalog::exists(ws, asset_type, &name).then_some(name)
}

fn parse_validated_harnesses(obj: &Map<String, Value>) -> Result<Vec<String>, PeracError> {
    let items = parse_string_array_strict(obj, "harnesses")?;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for raw in items {
        let token = raw.trim().to_ascii_lowercase();
        if token.is_empty() {
            return Err(PeracError::Validation(
                "plugin.json harnesses entry cannot be empty".to_string(),
            ));
        }
        if !HARNESS_NAMES.contains(&token.as_str()) {
            return Err(PeracError::Validation(format!(
                "plugin.json unknown harness \"{token}\" — expected {}",
                HARNESS_NAMES.join(", ")
            )));
        }
        if seen.insert(token.clone()) {
            out.push(token);
        }
    }
    Ok(out)
}

fn parse_string_array_strict(
    obj: &Map<String, Value>,
    key: &str,
) -> Result<Vec<String>, PeracError> {
    let Some(val) = obj.get(key) else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let Some(arr) = val.as_array() else {
        return Err(PeracError::Validation(format!(
            "plugin.json \"{key}\" must be an array"
        )));
    };
    let mut items = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(s) = item.as_str() else {
            return Err(PeracError::Validation(format!(
                "plugin.json \"{key}\" entries must be strings"
            )));
        };
        items.push(s.trim().to_string());
    }
    Ok(items)
}

fn extract_loose_strings(val: Option<&Value>) -> Vec<String> {
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .collect()
        })
        .unwrap_or_default()
}

enum SafeTreeEntry {
    Dir { rel_path: String },
    File { rel_path: String, src_path: PathBuf },
}

fn collect_safe_plugin_tree(
    canon_source: &Path,
    source_dir: &Path,
) -> Result<Vec<SafeTreeEntry>, PeracError> {
    let mut ancestors = HashSet::new();
    ancestors.insert(normalize_link_target(canon_source));
    let mut out = Vec::new();
    walk_plugin_dir(canon_source, source_dir, "", 0, &mut ancestors, &mut out)?;
    Ok(out)
}

fn walk_plugin_dir(
    canon_source: &Path,
    current_dir: &Path,
    rel_prefix: &str,
    depth: usize,
    ancestors: &mut HashSet<PathBuf>,
    out: &mut Vec<SafeTreeEntry>,
) -> Result<(), PeracError> {
    if depth > MAX_COPY_DEPTH {
        return Err(PeracError::Validation(
            "plugin directory exceeds maximum nesting depth".to_string(),
        ));
    }

    let mut dir_entries: Vec<_> = fs::read_dir(current_dir)?.collect::<Result<Vec<_>, _>>()?;
    dir_entries.sort_by_key(|e| e.file_name());

    for entry in dir_entries {
        let entry_path = entry.path();
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            return Err(PeracError::Validation(format!(
                "non-UTF8 filename in plugin source: {}",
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

        let (is_dir, is_file, norm_canon, copy_src) = if is_link {
            let canon_target = fs::canonicalize(&entry_path).map_err(|err| {
                PeracError::Validation(format!(
                    "cyclic or dangling symlink in plugin source at \"{}\": {err}",
                    entry_path.display()
                ))
            })?;
            if !path_starts_with(&canon_target, canon_source) {
                return Err(PeracError::PathConfinement(format!(
                    "{} escapes plugin source {}",
                    entry_path.display(),
                    canon_source.display()
                )));
            }
            let norm = normalize_link_target(&canon_target);
            if canon_target.is_dir() && ancestors.contains(&norm) {
                return Err(PeracError::Validation(format!(
                    "cyclic symlink detected in plugin source at \"{}\"",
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
            let ancestor_key = match norm_canon {
                Some(n) => n,
                None => normalize_link_target(&fs::canonicalize(&copy_src)?),
            };
            if !ancestors.insert(ancestor_key.clone()) {
                return Err(PeracError::Validation(format!(
                    "cyclic directory detected in plugin source at \"{}\"",
                    entry_path.display()
                )));
            }
            out.push(SafeTreeEntry::Dir {
                rel_path: rel_path.clone(),
            });
            let res = walk_plugin_dir(
                canon_source,
                &copy_src,
                &rel_path,
                depth + 1,
                ancestors,
                out,
            );
            ancestors.remove(&ancestor_key);
            res?;
        } else if is_file {
            out.push(SafeTreeEntry::File {
                rel_path,
                src_path: copy_src,
            });
        }
    }

    Ok(())
}
