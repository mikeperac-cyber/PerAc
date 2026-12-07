use std::collections::BTreeMap;
use std::fmt;
use std::fs;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{McpServerSpec, PeracError, Workspace, parse_frontmatter};

/// Asset categories managed in a PerAc workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetType {
    Skill,
    Agent,
    Mcp,
    Plugin,
}

impl AssetType {
    /// Returns all asset types in canonical catalog order.
    pub fn all() -> &'static [AssetType] {
        &[
            AssetType::Skill,
            AssetType::Agent,
            AssetType::Mcp,
            AssetType::Plugin,
        ]
    }

    /// Returns the lowercase asset type string.
    pub fn as_str(self) -> &'static str {
        match self {
            AssetType::Skill => "skill",
            AssetType::Agent => "agent",
            AssetType::Mcp => "mcp",
            AssetType::Plugin => "plugin",
        }
    }

    /// Returns the workspace directory name for this asset type.
    pub fn dir_name(self) -> &'static str {
        match self {
            AssetType::Skill => "skills",
            AssetType::Agent => "agents",
            AssetType::Mcp => "mcp",
            AssetType::Plugin => "plugins",
        }
    }
}

impl fmt::Display for AssetType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Discovered asset metadata from the workspace filesystem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    #[serde(rename = "type")]
    pub asset_type: AssetType,
    pub name: String,
    pub path: String,
    pub description: String,
}

/// Stateless catalog queries over a `Workspace`.
pub struct Catalog;

impl Catalog {
    /// Validates an asset name against `^[a-z0-9][a-z0-9-]*$`.
    pub fn is_valid_name(name: &str) -> bool {
        let mut bytes = name.bytes();
        let Some(first) = bytes.next() else {
            return false;
        };
        if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
            return false;
        }
        bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    }

    /// Returns the workspace-relative path used in `INDEX.md` for an asset.
    pub fn path_of(asset_type: AssetType, name: &str) -> String {
        match asset_type {
            AssetType::Skill => format!("skills/{name}"),
            AssetType::Agent => format!("agents/{name}.md"),
            AssetType::Mcp => format!("mcp/{name}"),
            AssetType::Plugin => format!("plugins/{name}"),
        }
    }

    /// Returns the workspace-relative entry file path for an asset.
    pub fn entry_of(asset_type: AssetType, name: &str) -> String {
        match asset_type {
            AssetType::Skill => format!("skills/{name}/SKILL.md"),
            AssetType::Agent => format!("agents/{name}.md"),
            AssetType::Mcp => format!("mcp/{name}/package.json"),
            AssetType::Plugin => format!("plugins/{name}/plugin.json"),
        }
    }

    /// Lists sorted asset names of the requested type, skipping `_`, `.`, and `README.md`.
    pub fn names(ws: &Workspace, asset_type: AssetType) -> Vec<String> {
        let Ok(dir) = ws.confine(asset_type.dir_name()) else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };

        let mut names = Vec::new();
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(name_str) = file_name.to_str() else {
                continue;
            };
            if name_str.starts_with('_') || name_str.starts_with('.') || name_str == "README.md" {
                continue;
            }
            match asset_type {
                AssetType::Agent => {
                    if let Some(stem) = name_str.strip_suffix(".md")
                        && !stem.is_empty()
                        && let Ok(confined) = ws.confine(&Self::path_of(asset_type, stem))
                        && confined.is_file()
                    {
                        names.push(stem.to_string());
                    }
                }
                AssetType::Skill | AssetType::Mcp | AssetType::Plugin => {
                    if let Ok(confined) = ws.confine(&Self::path_of(asset_type, name_str))
                        && confined.is_dir()
                    {
                        names.push(name_str.to_string());
                    }
                }
            }
        }
        names.sort();
        names
    }

    /// Checks whether an asset's entry file exists inside the workspace.
    pub fn exists(ws: &Workspace, asset_type: AssetType, name: &str) -> bool {
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            return false;
        }
        if asset_type == AssetType::Mcp {
            return ["mcp.json", "package.json", "Cargo.toml"]
                .iter()
                .any(|manifest| {
                    ws.confine(&format!("mcp/{name}/{manifest}"))
                        .is_ok_and(|p| p.is_file())
                });
        }
        let Ok(path) = ws.confine(&Self::entry_of(asset_type, name)) else {
            return false;
        };
        path.is_file()
    }

    /// Reads an asset's description from its frontmatter, JSON manifest, or Cargo manifest.
    pub fn describe(ws: &Workspace, asset_type: AssetType, name: &str) -> Option<String> {
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            return None;
        }
        match asset_type {
            AssetType::Skill | AssetType::Agent => {
                let path = ws.confine(&Self::entry_of(asset_type, name)).ok()?;
                let text = fs::read_to_string(path).ok()?;
                parse_frontmatter(&text)?.get("description").cloned()
            }
            AssetType::Plugin => {
                let path = ws.confine(&Self::entry_of(asset_type, name)).ok()?;
                let text = fs::read_to_string(path).ok()?;
                let json: serde_json::Value = serde_json::from_str(&text).ok()?;
                json.get("description")
                    .and_then(|val| val.as_str())
                    .map(str::to_string)
            }
            AssetType::Mcp => {
                if let Ok(mcp_json_path) = ws.confine(&format!("mcp/{name}/mcp.json"))
                    && mcp_json_path.is_file()
                    && let Ok(text) = fs::read_to_string(mcp_json_path)
                    && let Ok(json) = serde_json::from_str::<Value>(&text)
                    && let Some(desc) = json
                        .get("description")
                        .and_then(|val| val.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                {
                    return Some(desc.to_string());
                }

                if let Ok(pkg_path) = ws.confine(&format!("mcp/{name}/package.json"))
                    && pkg_path.is_file()
                    && let Ok(text) = fs::read_to_string(pkg_path)
                    && let Ok(json) = serde_json::from_str::<Value>(&text)
                    && let Some(desc) = json.get("description").and_then(|val| val.as_str())
                {
                    return Some(desc.to_string());
                }

                let cargo_path = ws.confine(&format!("mcp/{name}/Cargo.toml")).ok()?;
                let text = fs::read_to_string(cargo_path).ok()?;
                let manifest: toml::Value = toml::from_str(&text).ok()?;
                manifest
                    .get("package")
                    .and_then(|pkg| pkg.as_table())
                    .and_then(|pkg| pkg.get("description"))
                    .and_then(|val| val.as_str())
                    .map(str::to_string)
            }
        }
    }

    /// Discovers all assets across all four categories in sorted order.
    pub fn assets(ws: &Workspace) -> Vec<Asset> {
        let mut all = Vec::new();
        for &asset_type in AssetType::all() {
            for name in Self::names(ws, asset_type) {
                let path = Self::path_of(asset_type, &name);
                let description = Self::describe(ws, asset_type, &name).unwrap_or_default();
                all.push(Asset {
                    asset_type,
                    name,
                    path,
                    description,
                });
            }
        }
        all
    }

    /// Loads and validates `mcp/<name>/mcp.json` into an [`McpServerSpec`].
    ///
    /// Returns `Ok(None)` when `mcp/<name>/mcp.json` does not exist.
    pub fn load_mcp_manifest(
        ws: &Workspace,
        name: &str,
    ) -> Result<Option<McpServerSpec>, PeracError> {
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            return Err(PeracError::Validation(format!(
                "invalid mcp asset name \"{name}\""
            )));
        }
        let rel_path = format!("mcp/{name}/mcp.json");
        let abs_path = ws.confine(&rel_path)?;
        if !abs_path.is_file() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&abs_path)?;
        let val: Value = serde_json::from_str(&raw)
            .map_err(|err| PeracError::Validation(format!("{rel_path}: invalid JSON ({err})")))?;
        parse_mcp_manifest_value(name, &rel_path, &val)
            .map(Some)
            .map_err(|problems| PeracError::Validation(problems.join("; ")))
    }
}

/// Validates a parsed `mcp/<name>/mcp.json` JSON value and builds an [`McpServerSpec`].
pub(crate) fn parse_mcp_manifest_value(
    name: &str,
    rel_path: &str,
    val: &Value,
) -> Result<McpServerSpec, Vec<String>> {
    let Some(obj) = val.as_object() else {
        return Err(vec![format!("{rel_path}: expected JSON object")]);
    };

    let mut problems = Vec::new();
    let command = match obj
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(cmd) => cmd.to_string(),
        None => {
            problems.push(format!("{rel_path}: command is required"));
            String::new()
        }
    };

    let mut args = Vec::new();
    if let Some(args_val) = obj.get("args")
        && !args_val.is_null()
    {
        match args_val.as_array() {
            Some(arr) => {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        args.push(s.to_string());
                    } else {
                        problems.push(format!("{rel_path}: \"args\" entries must be strings"));
                        break;
                    }
                }
            }
            None => problems.push(format!("{rel_path}: \"args\" must be an array of strings")),
        }
    }

    let mut env = BTreeMap::new();
    if let Some(env_val) = obj.get("env")
        && !env_val.is_null()
    {
        match env_val.as_object() {
            Some(map) => {
                for (key, val) in map {
                    if let Some(s) = val.as_str() {
                        env.insert(key.clone(), s.to_string());
                    } else {
                        problems.push(format!("{rel_path}: \"env\" values must be strings"));
                        break;
                    }
                }
            }
            None => problems.push(format!(
                "{rel_path}: \"env\" must be an object of string values"
            )),
        }
    }

    if problems.is_empty() {
        Ok(McpServerSpec {
            name: name.to_string(),
            command,
            args,
            env,
        })
    } else {
        Err(problems)
    }
}
