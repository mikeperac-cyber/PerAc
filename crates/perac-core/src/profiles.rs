use std::fs;

use serde::{Deserialize, Serialize};

use crate::{AssetType, Catalog, PeracError, Workspace};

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
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            return Err(PeracError::Profile(format!(
                "invalid profile name \"{name}\""
            )));
        }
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
