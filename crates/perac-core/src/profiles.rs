use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::{AssetType, Catalog, PeracError, Workspace};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Named subset of workspace assets loaded from `profiles/<name>.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub agents: Vec<String>,
    #[serde(default)]
    pub mcp: Vec<String>,
}

impl Profile {
    /// Returns sorted profile names discovered under `profiles/*.json`.
    pub fn available(ws: &Workspace) -> Vec<String> {
        let Ok(dir) = ws.confine("profiles") else {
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
            if name_str.starts_with('.') {
                continue;
            }
            if let Some(stem) = name_str.strip_suffix(".json")
                && !stem.is_empty()
                && let Ok(confined) = ws.confine(&format!("profiles/{stem}.json"))
                && confined.is_file()
            {
                names.push(stem.to_string());
            }
        }
        names.sort();
        names
    }

    /// Loads and deserializes `profiles/<name>.json`.
    pub fn load(ws: &Workspace, name: &str) -> Result<Profile, PeracError> {
        validate_profile_name(name)?;
        let path = ws.confine(&format!("profiles/{name}.json"))?;
        if !path.is_file() {
            let all = Self::available(ws);
            let suffix = if all.is_empty() {
                String::new()
            } else {
                format!(" — available: {}", all.join(", "))
            };
            return Err(PeracError::Profile(format!(
                "no profile \"{name}\"{suffix}"
            )));
        }
        let content = fs::read_to_string(path)?;
        let profile: Profile = serde_json::from_str(&content).map_err(|err| {
            PeracError::Profile(format!("profiles/{name}.json is not valid JSON ({err})"))
        })?;
        Ok(profile)
    }

    /// Serializes and atomically writes `profiles/<name>.json` inside the workspace.
    pub fn save(&self, ws: &Workspace, name: &str) -> Result<PathBuf, PeracError> {
        validate_profile_name(name)?;
        let dir = ws.confine("profiles")?;
        fs::create_dir_all(&dir)?;

        let target_abs = ws.confine(&format!("profiles/{name}.json"))?;
        let mut rendered = serde_json::to_string_pretty(self)?;
        rendered.push('\n');

        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_rel = format!("profiles/.{name}.{}.{seq}.tmp", std::process::id());
        let tmp_abs = ws.confine(&tmp_rel)?;

        fs::write(&tmp_abs, rendered)?;
        if let Err(err) = fs::rename(&tmp_abs, &target_abs) {
            let _ = fs::remove_file(&tmp_abs);
            return Err(PeracError::Io(err));
        }
        Ok(target_abs)
    }

    /// Returns the asset names selected by this profile for the given asset type.
    pub fn select(&self, ws: &Workspace, asset_type: AssetType) -> Vec<String> {
        let wanted = match asset_type {
            AssetType::Skill => &self.skills,
            AssetType::Agent => &self.agents,
            AssetType::Mcp => &self.mcp,
            AssetType::Plugin => return Vec::new(),
        };

        let all = Catalog::names(ws, asset_type);
        if wanted.iter().any(|item| item == "*") {
            return all;
        }
        all.into_iter()
            .filter(|name| wanted.iter().any(|item| item == name))
            .collect()
    }

    /// Reports any non-wildcard profile entries that do not resolve to an existing asset.
    pub fn unknown_entries(&self, ws: &Workspace) -> Vec<String> {
        let mut problems = Vec::new();
        let groups = [
            (AssetType::Skill, "skills", &self.skills),
            (AssetType::Agent, "agents", &self.agents),
            (AssetType::Mcp, "mcp", &self.mcp),
        ];

        for (asset_type, key, entries) in groups {
            for entry in entries {
                if entry == "*" {
                    continue;
                }
                if !Catalog::exists(ws, asset_type, entry) {
                    problems.push(format!("{key} entry \"{entry}\" does not exist"));
                }
            }
        }
        problems
    }
}

fn validate_profile_name(name: &str) -> Result<(), PeracError> {
    if name.is_empty()
        || name.starts_with('.')
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.contains('\0')
    {
        return Err(PeracError::Profile(format!(
            "invalid profile name \"{name}\""
        )));
    }
    Ok(())
}
