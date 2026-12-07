use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::link_state::{
    LinkStatus, backup_path, bytes_hash, classify_link, create_link, is_link_or_junction,
    is_windows_privilege_error, remove_link_only,
};
use crate::sync::SyncAction;
use crate::{AssetType, Catalog, PeracError, Workspace, parse_frontmatter};

pub use crate::HARNESS_NAMES;

/// First-class harness targets managed by PerAc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HarnessKind {
    Claude,
    Codex,
    Cursor,
    Gemini,
}

impl HarnessKind {
    /// All supported harnesses in canonical order.
    pub const ALL: [HarnessKind; 4] = [
        HarnessKind::Claude,
        HarnessKind::Codex,
        HarnessKind::Cursor,
        HarnessKind::Gemini,
    ];

    /// Canonical lowercase identifier for this harness.
    pub fn as_str(self) -> &'static str {
        match self {
            HarnessKind::Claude => "claude",
            HarnessKind::Codex => "codex",
            HarnessKind::Cursor => "cursor",
            HarnessKind::Gemini => "gemini",
        }
    }
}

impl fmt::Display for HarnessKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for HarnessKind {
    type Err = PeracError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "claude" => Ok(HarnessKind::Claude),
            "codex" => Ok(HarnessKind::Codex),
            "cursor" => Ok(HarnessKind::Cursor),
            "gemini" => Ok(HarnessKind::Gemini),
            other => Err(PeracError::Validation(format!(
                "unknown harness \"{other}\" — expected {}",
                HARNESS_NAMES.join(", ")
            ))),
        }
    }
}

/// Stdio MCP server definition registered across harnesses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerSpec {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

/// Result of registering (or planning to register) an MCP server in a harness config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRegistrationStatus {
    pub harness: HarnessKind,
    pub name: String,
    pub action: String,
    pub applied: bool,
    pub backup: Option<String>,
}

/// Inspection state of an expected MCP server in a harness configuration file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum McpCheckState {
    Registered,
    MissingConfig,
    NotRegistered,
    InvalidConfig { reason: String },
}

/// Adapter interface implemented by every first-class harness target.
pub trait HarnessAdapter {
    fn kind(&self) -> HarnessKind;
    fn default_root(&self) -> PathBuf;
    fn asset_dest(
        &self,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        name_collides: bool,
    ) -> Option<PathBuf>;
    fn mcp_config_path(&self, base: &Path) -> PathBuf;
    fn inspect_asset(
        &self,
        ws: &Workspace,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        name_collides: bool,
    ) -> LinkStatus;
    #[allow(clippy::too_many_arguments)]
    fn sync_asset(
        &self,
        ws: &Workspace,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        name_collides: bool,
        force: bool,
        apply: bool,
    ) -> Result<SyncAction, PeracError>;
    fn register_mcp(
        &self,
        base: &Path,
        spec: &McpServerSpec,
        apply: bool,
    ) -> Result<McpRegistrationStatus, PeracError>;
    fn inspect_mcp(&self, base: &Path, name: &str) -> McpCheckState;
}

/// Instantiates the adapter for `kind`.
pub fn adapter(kind: HarnessKind) -> Box<dyn HarnessAdapter> {
    match kind {
        HarnessKind::Claude => Box::new(LinkHarnessAdapter {
            kind: HarnessKind::Claude,
            dir_name: ".claude",
        }),
        HarnessKind::Codex => Box::new(LinkHarnessAdapter {
            kind: HarnessKind::Codex,
            dir_name: ".codex",
        }),
        HarnessKind::Cursor => Box::new(CursorAdapter),
        HarnessKind::Gemini => Box::new(LinkHarnessAdapter {
            kind: HarnessKind::Gemini,
            dir_name: ".gemini",
        }),
    }
}

/// Renders a Cursor `.mdc` rule file with JSON-quoted single-line YAML description
/// and strips any leading YAML frontmatter from `body`.
pub fn render_cursor_mdc(description: &str, body: &str) -> String {
    let one_line: String = description.split_whitespace().collect::<Vec<_>>().join(" ");
    let quoted_desc = serde_json::to_string(&one_line).unwrap_or_else(|_| "\"\"".to_string());
    let clean_body = strip_frontmatter(body);
    format!("---\ndescription: {quoted_desc}\nglobs:\nalwaysApply: false\n---\n\n{clean_body}\n")
}

fn strip_frontmatter(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let no_bom = normalized.strip_prefix('\u{FEFF}').unwrap_or(&normalized);
    let mut lines = no_bom.split('\n');
    if lines.next() != Some("---") {
        return no_bom.trim().to_string();
    }

    let mut rest = Vec::new();
    let mut closed = false;
    for line in lines {
        if !closed {
            if line == "---" {
                closed = true;
            }
        } else {
            rest.push(line);
        }
    }

    if !closed {
        no_bom.trim().to_string()
    } else {
        rest.join("\n").trim().to_string()
    }
}

fn home_dot_dir(dir_name: &str) -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(dir_name)
}

fn standard_asset_dest(base: &Path, asset_type: AssetType, name: &str) -> Option<PathBuf> {
    match asset_type {
        AssetType::Skill => Some(base.join("skills").join(name)),
        AssetType::Agent => Some(base.join("agents").join(format!("{name}.md"))),
        AssetType::Mcp | AssetType::Plugin => None,
    }
}

fn backup_file_name(path: &Path) -> Option<String> {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

struct LinkHarnessAdapter {
    kind: HarnessKind,
    dir_name: &'static str,
}

impl HarnessAdapter for LinkHarnessAdapter {
    fn kind(&self) -> HarnessKind {
        self.kind
    }

    fn default_root(&self) -> PathBuf {
        home_dot_dir(self.dir_name)
    }

    fn asset_dest(
        &self,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        _name_collides: bool,
    ) -> Option<PathBuf> {
        standard_asset_dest(base, asset_type, name)
    }

    fn mcp_config_path(&self, base: &Path) -> PathBuf {
        match self.kind {
            HarnessKind::Claude => base.parent().unwrap_or(base).join(".claude.json"),
            HarnessKind::Codex => base.join("config.toml"),
            HarnessKind::Gemini => base.join("settings.json"),
            HarnessKind::Cursor => base.join("mcp.json"),
        }
    }

    fn inspect_asset(
        &self,
        ws: &Workspace,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        name_collides: bool,
    ) -> LinkStatus {
        let Some(dest) = self.asset_dest(base, asset_type, name, name_collides) else {
            return LinkStatus::Missing;
        };
        if fs::symlink_metadata(&dest).is_err() {
            return LinkStatus::Missing;
        }
        let asset_path = Catalog::path_of(asset_type, name);
        let repo_path = ws
            .confine(&asset_path)
            .unwrap_or_else(|_| ws.root().join(&asset_path));
        classify_link(ws, &dest, &repo_path)
    }

    fn sync_asset(
        &self,
        ws: &Workspace,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        name_collides: bool,
        force: bool,
        apply: bool,
    ) -> Result<SyncAction, PeracError> {
        let asset_path = Catalog::path_of(asset_type, name);
        let Some(dest) = self.asset_dest(base, asset_type, name, name_collides) else {
            return Err(PeracError::Validation(format!(
                "{} has no destination for {}",
                self.kind, asset_path
            )));
        };
        let repo_path = ws.confine(&asset_path)?;
        let is_dir = asset_type == AssetType::Skill;
        let state = classify_link(ws, &dest, &repo_path);

        if !apply {
            let planned = match state {
                LinkStatus::Linked { .. } => {
                    if force && !points_to_exact_repo_path(&dest, &repo_path) {
                        "would re-link"
                    } else {
                        "skip (linked)"
                    }
                }
                LinkStatus::Missing => "would link",
                LinkStatus::Dangling { .. } => "would re-link",
                LinkStatus::Foreign { .. } => {
                    if force {
                        "would re-link"
                    } else {
                        "skip (foreign link)"
                    }
                }
                LinkStatus::Copy { drifted: true } => {
                    if force {
                        "would backup and link"
                    } else {
                        "skip (drifted copy)"
                    }
                }
                LinkStatus::Copy { drifted: false } => {
                    if force {
                        "would backup and link"
                    } else {
                        "skip (exists)"
                    }
                }
                LinkStatus::Orphan => "skip (orphan)",
            };
            return Ok(SyncAction {
                harness: self.kind,
                asset: asset_path,
                action: planned.to_string(),
                applied: false,
                backup: None,
            });
        }

        let mut backup = None;
        let action = match state {
            LinkStatus::Linked { .. } => {
                if force && !points_to_exact_repo_path(&dest, &repo_path) {
                    remove_link_only(&dest)?;
                    create_or_fallback_copy(&repo_path, &dest, is_dir, "re-linked")?
                } else {
                    return Ok(SyncAction {
                        harness: self.kind,
                        asset: asset_path,
                        action: "skip (linked)".to_string(),
                        applied: false,
                        backup: None,
                    });
                }
            }
            LinkStatus::Missing => create_or_fallback_copy(&repo_path, &dest, is_dir, "linked")?,
            LinkStatus::Dangling { .. } => {
                remove_link_only(&dest)?;
                create_or_fallback_copy(&repo_path, &dest, is_dir, "re-linked")?
            }
            LinkStatus::Foreign { .. } => {
                if !force {
                    return Ok(SyncAction {
                        harness: self.kind,
                        asset: asset_path,
                        action: "skip (foreign link)".to_string(),
                        applied: false,
                        backup: None,
                    });
                }
                remove_link_only(&dest)?;
                create_or_fallback_copy(&repo_path, &dest, is_dir, "re-linked")?
            }
            LinkStatus::Copy { drifted } => {
                if !force {
                    let msg = if drifted {
                        "skip (drifted copy)"
                    } else {
                        "skip (exists)"
                    };
                    return Ok(SyncAction {
                        harness: self.kind,
                        asset: asset_path,
                        action: msg.to_string(),
                        applied: false,
                        backup: None,
                    });
                }
                let bak = backup_path(&dest);
                fs::rename(&dest, &bak)?;
                backup = backup_file_name(&bak);
                create_or_fallback_copy(&repo_path, &dest, is_dir, "linked")?
            }
            LinkStatus::Orphan => {
                return Ok(SyncAction {
                    harness: self.kind,
                    asset: asset_path,
                    action: "skip (orphan)".to_string(),
                    applied: false,
                    backup: None,
                });
            }
        };

        Ok(SyncAction {
            harness: self.kind,
            asset: asset_path,
            action,
            applied: true,
            backup,
        })
    }

    fn register_mcp(
        &self,
        base: &Path,
        spec: &McpServerSpec,
        apply: bool,
    ) -> Result<McpRegistrationStatus, PeracError> {
        let cfg = self.mcp_config_path(base);
        match self.kind {
            HarnessKind::Codex => register_toml_mcp(self.kind, &cfg, spec, apply),
            HarnessKind::Claude | HarnessKind::Gemini | HarnessKind::Cursor => {
                register_json_mcp(self.kind, &cfg, spec, apply)
            }
        }
    }

    fn inspect_mcp(&self, base: &Path, name: &str) -> McpCheckState {
        let cfg = self.mcp_config_path(base);
        match self.kind {
            HarnessKind::Codex => inspect_toml_mcp(&cfg, name),
            HarnessKind::Claude | HarnessKind::Gemini | HarnessKind::Cursor => {
                inspect_json_mcp(&cfg, name)
            }
        }
    }
}

struct CursorAdapter;

impl CursorAdapter {
    fn expected_mdc(
        &self,
        ws: &Workspace,
        asset_type: AssetType,
        name: &str,
    ) -> Result<String, PeracError> {
        let entry_rel = Catalog::entry_of(asset_type, name);
        let entry_path = ws.confine(&entry_rel)?;
        let raw = fs::read_to_string(entry_path)?;
        let desc = parse_frontmatter(&raw)
            .and_then(|fm| fm.get("description").cloned())
            .unwrap_or_default();
        Ok(render_cursor_mdc(&desc, &raw))
    }
}

impl HarnessAdapter for CursorAdapter {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Cursor
    }

    fn default_root(&self) -> PathBuf {
        home_dot_dir(".cursor")
    }

    fn asset_dest(
        &self,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        _name_collides: bool,
    ) -> Option<PathBuf> {
        match asset_type {
            AssetType::Skill => Some(base.join("rules").join(format!("{name}.mdc"))),
            AssetType::Agent => Some(base.join("rules").join(format!("agent-{name}.mdc"))),
            AssetType::Mcp | AssetType::Plugin => None,
        }
    }

    fn mcp_config_path(&self, base: &Path) -> PathBuf {
        base.join("mcp.json")
    }

    fn inspect_asset(
        &self,
        ws: &Workspace,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        name_collides: bool,
    ) -> LinkStatus {
        let Some(dest) = self.asset_dest(base, asset_type, name, name_collides) else {
            return LinkStatus::Missing;
        };
        let meta = match fs::symlink_metadata(&dest) {
            Ok(meta) => meta,
            Err(_) => return LinkStatus::Missing,
        };
        let Ok(expected) = self.expected_mdc(ws, asset_type, name) else {
            return LinkStatus::Orphan;
        };

        let Ok(actual) = fs::read(&dest) else {
            if is_link_or_junction(&dest, &meta) {
                return LinkStatus::Dangling {
                    target: Catalog::path_of(asset_type, name),
                };
            }
            return LinkStatus::Copy { drifted: true };
        };

        if bytes_hash(&actual) == bytes_hash(expected.as_bytes()) {
            LinkStatus::Linked {
                target: Catalog::path_of(asset_type, name),
            }
        } else {
            LinkStatus::Copy { drifted: true }
        }
    }

    fn sync_asset(
        &self,
        ws: &Workspace,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        name_collides: bool,
        force: bool,
        apply: bool,
    ) -> Result<SyncAction, PeracError> {
        let asset_path = Catalog::path_of(asset_type, name);
        let Some(dest) = self.asset_dest(base, asset_type, name, name_collides) else {
            return Err(PeracError::Validation(format!(
                "cursor has no destination for {asset_path}"
            )));
        };
        let expected = self.expected_mdc(ws, asset_type, name)?;
        let status = self.inspect_asset(ws, base, asset_type, name, name_collides);

        if !apply {
            let planned = match status {
                LinkStatus::Missing => "would write",
                LinkStatus::Linked { .. } => "skip (up to date)",
                LinkStatus::Copy { .. }
                | LinkStatus::Dangling { .. }
                | LinkStatus::Foreign { .. } => {
                    if force {
                        "would backup and update"
                    } else {
                        "skip (drifted)"
                    }
                }
                LinkStatus::Orphan => "skip (orphan)",
            };
            return Ok(SyncAction {
                harness: HarnessKind::Cursor,
                asset: asset_path,
                action: planned.to_string(),
                applied: false,
                backup: None,
            });
        }

        match status {
            LinkStatus::Linked { .. } => Ok(SyncAction {
                harness: HarnessKind::Cursor,
                asset: asset_path,
                action: "skip (up to date)".to_string(),
                applied: false,
                backup: None,
            }),
            LinkStatus::Missing => {
                write_cursor_mdc(&dest, &expected)?;
                Ok(SyncAction {
                    harness: HarnessKind::Cursor,
                    asset: asset_path,
                    action: "written".to_string(),
                    applied: true,
                    backup: None,
                })
            }
            LinkStatus::Copy { .. } | LinkStatus::Dangling { .. } | LinkStatus::Foreign { .. } => {
                if !force {
                    return Ok(SyncAction {
                        harness: HarnessKind::Cursor,
                        asset: asset_path,
                        action: "skip (drifted)".to_string(),
                        applied: false,
                        backup: None,
                    });
                }
                let backup = backup_existing_dest(&dest)?;
                write_cursor_mdc(&dest, &expected)?;
                Ok(SyncAction {
                    harness: HarnessKind::Cursor,
                    asset: asset_path,
                    action: "updated".to_string(),
                    applied: true,
                    backup,
                })
            }
            LinkStatus::Orphan => Ok(SyncAction {
                harness: HarnessKind::Cursor,
                asset: asset_path,
                action: "skip (orphan)".to_string(),
                applied: false,
                backup: None,
            }),
        }
    }

    fn register_mcp(
        &self,
        base: &Path,
        spec: &McpServerSpec,
        apply: bool,
    ) -> Result<McpRegistrationStatus, PeracError> {
        let cfg = self.mcp_config_path(base);
        register_json_mcp(HarnessKind::Cursor, &cfg, spec, apply)
    }

    fn inspect_mcp(&self, base: &Path, name: &str) -> McpCheckState {
        let cfg = self.mcp_config_path(base);
        inspect_json_mcp(&cfg, name)
    }
}

pub(crate) fn write_cursor_mdc(dest: &Path, content: &str) -> Result<(), PeracError> {
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(dest, content.as_bytes())?;
    Ok(())
}

pub(crate) fn backup_existing_dest(dest: &Path) -> Result<Option<String>, PeracError> {
    let Ok(meta) = fs::symlink_metadata(dest) else {
        return Ok(None);
    };
    if is_link_or_junction(dest, &meta) {
        remove_link_only(dest)?;
        return Ok(None);
    }
    let bak = backup_path(dest);
    fs::rename(dest, &bak)?;
    Ok(backup_file_name(&bak))
}

fn points_to_exact_repo_path(dest: &Path, repo_path: &Path) -> bool {
    match (fs::canonicalize(dest), fs::canonicalize(repo_path)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

pub(crate) fn create_or_fallback_copy(
    repo_path: &Path,
    dest: &Path,
    is_dir: bool,
    ok_action: &str,
) -> Result<String, PeracError> {
    match create_link(repo_path, dest, is_dir) {
        Ok(()) => Ok(ok_action.to_string()),
        Err(err) if !is_dir && is_windows_privilege_error(&err) => {
            if let Some(parent) = dest.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)?;
            }
            fs::copy(repo_path, dest)?;
            Ok("copied (developer mode off)".to_string())
        }
        Err(err) => Err(err),
    }
}

fn register_json_mcp(
    kind: HarnessKind,
    config_path: &Path,
    spec: &McpServerSpec,
    apply: bool,
) -> Result<McpRegistrationStatus, PeracError> {
    let existed_file = config_path.exists();
    let mut root = if existed_file {
        let raw = fs::read_to_string(config_path)?;
        serde_json::from_str::<serde_json::Value>(&raw)?
    } else {
        serde_json::json!({})
    };

    let root_obj = root.as_object_mut().ok_or_else(|| {
        PeracError::Validation(format!(
            "{} must contain a JSON object",
            config_path.display()
        ))
    })?;

    let servers_val = root_obj
        .entry("mcpServers")
        .or_insert_with(|| serde_json::json!({}));
    let servers = servers_val.as_object_mut().ok_or_else(|| {
        PeracError::Validation(format!(
            "{}: \"mcpServers\" must be a JSON object",
            config_path.display()
        ))
    })?;

    let mut entry = serde_json::json!({
        "command": spec.command,
        "args": spec.args,
    });
    if !spec.env.is_empty()
        && let Some(entry_obj) = entry.as_object_mut()
    {
        entry_obj.insert("env".to_string(), serde_json::to_value(&spec.env)?);
    }
    let existed_entry = servers.contains_key(&spec.name);
    if servers.get(&spec.name) == Some(&entry) {
        return Ok(McpRegistrationStatus {
            harness: kind,
            name: spec.name.clone(),
            action: "unchanged".to_string(),
            applied: false,
            backup: None,
        });
    }

    if !apply {
        let planned = if existed_entry {
            "would update"
        } else {
            "would register"
        };
        return Ok(McpRegistrationStatus {
            harness: kind,
            name: spec.name.clone(),
            action: planned.to_string(),
            applied: false,
            backup: None,
        });
    }

    servers.insert(spec.name.clone(), entry);
    let mut rendered = serde_json::to_string_pretty(&root)?;
    rendered.push('\n');
    let backup = write_config_with_backup(config_path, existed_file, &rendered)?;

    Ok(McpRegistrationStatus {
        harness: kind,
        name: spec.name.clone(),
        action: if existed_entry {
            "updated".to_string()
        } else {
            "registered".to_string()
        },
        applied: true,
        backup,
    })
}

fn write_config_with_backup(
    config_path: &Path,
    existed_file: bool,
    rendered: &str,
) -> Result<Option<String>, PeracError> {
    let backup = if existed_file {
        let bak = backup_path(config_path);
        fs::copy(config_path, &bak)?;
        backup_file_name(&bak)
    } else {
        if let Some(parent) = config_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        None
    };

    fs::write(config_path, rendered)?;
    Ok(backup)
}

fn inspect_json_mcp(config_path: &Path, name: &str) -> McpCheckState {
    if !config_path.exists() {
        return McpCheckState::MissingConfig;
    }
    let raw = match fs::read_to_string(config_path) {
        Ok(raw) => raw,
        Err(err) => {
            return McpCheckState::InvalidConfig {
                reason: err.to_string(),
            };
        }
    };
    let val: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(val) => val,
        Err(err) => {
            return McpCheckState::InvalidConfig {
                reason: err.to_string(),
            };
        }
    };
    let Some(obj) = val.as_object() else {
        return McpCheckState::InvalidConfig {
            reason: "root JSON value is not an object".to_string(),
        };
    };
    let Some(servers) = obj.get("mcpServers") else {
        return McpCheckState::NotRegistered;
    };
    let Some(servers_obj) = servers.as_object() else {
        return McpCheckState::InvalidConfig {
            reason: "\"mcpServers\" is not an object".to_string(),
        };
    };
    match servers_obj.get(name) {
        Some(entry) if entry.is_object() => McpCheckState::Registered,
        Some(_) => McpCheckState::InvalidConfig {
            reason: format!("mcpServers.{name} is not an object"),
        },
        None => McpCheckState::NotRegistered,
    }
}

fn register_toml_mcp(
    kind: HarnessKind,
    config_path: &Path,
    spec: &McpServerSpec,
    apply: bool,
) -> Result<McpRegistrationStatus, PeracError> {
    let existed_file = config_path.exists();
    let mut root = if existed_file {
        let raw = fs::read_to_string(config_path)?;
        toml::from_str::<toml::Table>(&raw)?
    } else {
        toml::Table::new()
    };

    let servers_val = root
        .entry("mcp_servers".to_string())
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let servers = servers_val.as_table_mut().ok_or_else(|| {
        PeracError::Validation(format!(
            "{}: [mcp_servers] must be a TOML table",
            config_path.display()
        ))
    })?;

    let mut entry = toml::Table::new();
    entry.insert(
        "command".to_string(),
        toml::Value::String(spec.command.clone()),
    );
    entry.insert(
        "args".to_string(),
        toml::Value::Array(
            spec.args
                .iter()
                .map(|a| toml::Value::String(a.clone()))
                .collect(),
        ),
    );
    if !spec.env.is_empty() {
        let mut env_table = toml::Table::new();
        for (k, v) in &spec.env {
            env_table.insert(k.clone(), toml::Value::String(v.clone()));
        }
        entry.insert("env".to_string(), toml::Value::Table(env_table));
    }
    let entry_val = toml::Value::Table(entry);

    let existed_entry = servers.contains_key(&spec.name);
    if servers.get(&spec.name) == Some(&entry_val) {
        return Ok(McpRegistrationStatus {
            harness: kind,
            name: spec.name.clone(),
            action: "unchanged".to_string(),
            applied: false,
            backup: None,
        });
    }

    if !apply {
        let planned = if existed_entry {
            "would update"
        } else {
            "would register"
        };
        return Ok(McpRegistrationStatus {
            harness: kind,
            name: spec.name.clone(),
            action: planned.to_string(),
            applied: false,
            backup: None,
        });
    }

    servers.insert(spec.name.clone(), entry_val);
    let rendered = toml::to_string_pretty(&root)?;
    let backup = write_config_with_backup(config_path, existed_file, &rendered)?;

    Ok(McpRegistrationStatus {
        harness: kind,
        name: spec.name.clone(),
        action: if existed_entry {
            "updated".to_string()
        } else {
            "registered".to_string()
        },
        applied: true,
        backup,
    })
}

fn inspect_toml_mcp(config_path: &Path, name: &str) -> McpCheckState {
    if !config_path.exists() {
        return McpCheckState::MissingConfig;
    }
    let raw = match fs::read_to_string(config_path) {
        Ok(raw) => raw,
        Err(err) => {
            return McpCheckState::InvalidConfig {
                reason: err.to_string(),
            };
        }
    };
    let table: toml::Table = match toml::from_str(&raw) {
        Ok(table) => table,
        Err(err) => {
            return McpCheckState::InvalidConfig {
                reason: err.to_string(),
            };
        }
    };
    let Some(servers) = table.get("mcp_servers") else {
        return McpCheckState::NotRegistered;
    };
    let Some(servers_table) = servers.as_table() else {
        return McpCheckState::InvalidConfig {
            reason: "[mcp_servers] is not a table".to_string(),
        };
    };
    match servers_table.get(name) {
        Some(entry) if entry.is_table() => McpCheckState::Registered,
        Some(_) => McpCheckState::InvalidConfig {
            reason: format!("[mcp_servers.{name}] is not a table"),
        },
        None => McpCheckState::NotRegistered,
    }
}
