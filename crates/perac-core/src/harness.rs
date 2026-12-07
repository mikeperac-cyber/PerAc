use std::collections::{BTreeMap, HashSet};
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
    OpenCode,
    Windsurf,
    Cline,
    Copilot,
}

impl HarnessKind {
    /// Original four core harnesses used as a fallback when no harness directories exist yet.
    pub const CORE: [HarnessKind; 4] = [
        HarnessKind::Claude,
        HarnessKind::Codex,
        HarnessKind::Cursor,
        HarnessKind::Gemini,
    ];

    /// All supported harnesses in canonical order.
    pub const ALL: [HarnessKind; 8] = [
        HarnessKind::Claude,
        HarnessKind::Codex,
        HarnessKind::Cursor,
        HarnessKind::Gemini,
        HarnessKind::OpenCode,
        HarnessKind::Windsurf,
        HarnessKind::Cline,
        HarnessKind::Copilot,
    ];

    /// Canonical lowercase identifier for this harness.
    pub fn as_str(self) -> &'static str {
        match self {
            HarnessKind::Claude => "claude",
            HarnessKind::Codex => "codex",
            HarnessKind::Cursor => "cursor",
            HarnessKind::Gemini => "gemini",
            HarnessKind::OpenCode => "opencode",
            HarnessKind::Windsurf => "windsurf",
            HarnessKind::Cline => "cline",
            HarnessKind::Copilot => "copilot",
        }
    }

    /// Returns `true` when this harness renders deterministic hashed rule/instruction files
    /// rather than symlinking workspace directories and files.
    pub fn uses_generated_rules(self) -> bool {
        matches!(
            self,
            HarnessKind::Cursor | HarnessKind::Windsurf | HarnessKind::Cline | HarnessKind::Copilot
        )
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
            "opencode" => Ok(HarnessKind::OpenCode),
            "windsurf" => Ok(HarnessKind::Windsurf),
            "cline" => Ok(HarnessKind::Cline),
            "copilot" => Ok(HarnessKind::Copilot),
            other => Err(PeracError::Validation(format!(
                "unknown harness \"{other}\" — expected {}",
                HARNESS_NAMES.join(", ")
            ))),
        }
    }
}

/// Scope for harness directory roots and MCP configuration resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HarnessScope {
    #[default]
    Global,
    Project,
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
    fn default_project_root(&self, project_root: &Path) -> PathBuf;
    fn asset_dest(
        &self,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        name_collides: bool,
    ) -> Option<PathBuf>;
    fn mcp_config_path_for_scope(&self, base: &Path, scope: HarnessScope) -> PathBuf;
    fn mcp_config_path(&self, base: &Path) -> PathBuf {
        self.mcp_config_path_for_scope(base, HarnessScope::Global)
    }
    fn inspect_asset(
        &self,
        ws: &Workspace,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        name_collides: bool,
    ) -> LinkStatus;
    #[allow(clippy::too_many_arguments)]
    fn sync_asset_with_options(
        &self,
        ws: &Workspace,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        name_collides: bool,
        force: bool,
        copy_only: bool,
        apply: bool,
    ) -> Result<SyncAction, PeracError>;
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
    ) -> Result<SyncAction, PeracError> {
        self.sync_asset_with_options(
            ws,
            base,
            asset_type,
            name,
            name_collides,
            force,
            false,
            apply,
        )
    }
    fn register_mcp_in_scope(
        &self,
        base: &Path,
        scope: HarnessScope,
        spec: &McpServerSpec,
        apply: bool,
    ) -> Result<McpRegistrationStatus, PeracError>;
    fn register_mcp(
        &self,
        base: &Path,
        spec: &McpServerSpec,
        apply: bool,
    ) -> Result<McpRegistrationStatus, PeracError> {
        self.register_mcp_in_scope(base, HarnessScope::Global, spec, apply)
    }
    fn inspect_mcp_in_scope(&self, base: &Path, scope: HarnessScope, name: &str) -> McpCheckState;
    fn inspect_mcp(&self, base: &Path, name: &str) -> McpCheckState {
        self.inspect_mcp_in_scope(base, HarnessScope::Global, name)
    }
}

/// Instantiates the adapter for `kind`.
pub fn adapter(kind: HarnessKind) -> Box<dyn HarnessAdapter> {
    match kind {
        HarnessKind::Claude | HarnessKind::Codex | HarnessKind::Gemini => {
            Box::new(LinkHarnessAdapter { kind })
        }
        HarnessKind::OpenCode => Box::new(OpenCodeAdapter),
        HarnessKind::Cursor => Box::new(CursorAdapter),
        HarnessKind::Windsurf => Box::new(WindsurfAdapter),
        HarnessKind::Cline => Box::new(ClineAdapter),
        HarnessKind::Copilot => Box::new(CopilotAdapter),
    }
}

/// Renders a Cursor `.mdc` rule file with JSON-quoted single-line YAML description
/// and strips any leading YAML frontmatter from `body`.
pub fn render_cursor_mdc(description: &str, body: &str) -> String {
    let quoted_desc = quoted_one_line_desc(description);
    let clean_body = strip_frontmatter(body);
    format!("---\ndescription: {quoted_desc}\nglobs:\nalwaysApply: false\n---\n\n{clean_body}\n")
}

/// Renders a Windsurf `.md` rule file with model-decision trigger frontmatter.
pub fn render_windsurf_rule(description: &str, body: &str) -> String {
    let quoted_desc = quoted_one_line_desc(description);
    let clean_body = strip_frontmatter(body);
    format!("---\ntrigger: model_decision\ndescription: {quoted_desc}\n---\n\n{clean_body}\n")
}

/// Renders a Cline `.md` rule file with clean single-line YAML frontmatter description.
pub fn render_cline_rule(description: &str, body: &str) -> String {
    let quoted_desc = quoted_one_line_desc(description);
    let clean_body = strip_frontmatter(body);
    format!("---\ndescription: {quoted_desc}\n---\n\n{clean_body}\n")
}

/// Renders a GitHub Copilot `.instructions.md` file for a skill.
pub fn render_copilot_instruction(description: &str, body: &str) -> String {
    let quoted_desc = quoted_one_line_desc(description);
    let clean_body = strip_frontmatter(body);
    format!("---\ndescription: {quoted_desc}\napplyTo: \"**\"\n---\n\n{clean_body}\n")
}

/// Renders a GitHub Copilot `.agent.md` file for an agent.
pub fn render_copilot_agent(name: &str, description: &str, body: &str) -> String {
    let quoted_desc = quoted_one_line_desc(description);
    let clean_body = strip_frontmatter(body);
    format!("---\nname: {name}\ndescription: {quoted_desc}\n---\n\n{clean_body}\n")
}

/// Computes the expected generated rule/instruction file content for a generated-rule harness,
/// or `Ok(None)` when `kind` is link-based or `asset_type` has no generated output.
pub(crate) fn render_generated_asset(
    ws: &Workspace,
    kind: HarnessKind,
    asset_type: AssetType,
    name: &str,
) -> Result<Option<String>, PeracError> {
    if !kind.uses_generated_rules() || !matches!(asset_type, AssetType::Skill | AssetType::Agent) {
        return Ok(None);
    }
    let entry_rel = Catalog::entry_of(asset_type, name);
    let entry_path = ws.confine(&entry_rel)?;
    let raw = fs::read_to_string(entry_path)?;
    let desc = parse_frontmatter(&raw)
        .and_then(|fm| fm.get("description").cloned())
        .unwrap_or_default();

    let rendered = match kind {
        HarnessKind::Cursor => render_cursor_mdc(&desc, &raw),
        HarnessKind::Windsurf => render_windsurf_rule(&desc, &raw),
        HarnessKind::Cline => render_cline_rule(&desc, &raw),
        HarnessKind::Copilot => match asset_type {
            AssetType::Skill => render_copilot_instruction(&desc, &raw),
            AssetType::Agent => render_copilot_agent(name, &desc, &raw),
            AssetType::Mcp | AssetType::Plugin => return Ok(None),
        },
        HarnessKind::Claude | HarnessKind::Codex | HarnessKind::Gemini | HarnessKind::OpenCode => {
            return Ok(None);
        }
    };
    Ok(Some(rendered))
}

fn quoted_one_line_desc(description: &str) -> String {
    let one_line: String = description.split_whitespace().collect::<Vec<_>>().join(" ");
    serde_json::to_string(&one_line).unwrap_or_else(|_| "\"\"".to_string())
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

fn home_dir_or_dot() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

fn default_root_for(kind: HarnessKind) -> PathBuf {
    let home = home_dir_or_dot();
    match kind {
        HarnessKind::Claude => home.join(".claude"),
        HarnessKind::Codex => home.join(".codex"),
        HarnessKind::Cursor => home.join(".cursor"),
        HarnessKind::Gemini => home.join(".gemini"),
        HarnessKind::OpenCode => home.join(".config").join("opencode"),
        HarnessKind::Windsurf => home.join(".codeium").join("windsurf"),
        HarnessKind::Cline => home.join(".cline"),
        HarnessKind::Copilot => home.join(".copilot"),
    }
}

fn default_project_root_for(kind: HarnessKind, project_root: &Path) -> PathBuf {
    match kind {
        HarnessKind::Claude => project_root.join(".claude"),
        HarnessKind::Codex => project_root.join(".codex"),
        HarnessKind::Cursor => project_root.join(".cursor"),
        HarnessKind::Gemini => project_root.join(".gemini"),
        HarnessKind::OpenCode => project_root.join(".opencode"),
        HarnessKind::Windsurf => project_root.join(".windsurf"),
        HarnessKind::Cline => project_root.join(".clinerules"),
        HarnessKind::Copilot => project_root.join(".github"),
    }
}

fn asset_dest_for(
    kind: HarnessKind,
    base: &Path,
    asset_type: AssetType,
    name: &str,
) -> Option<PathBuf> {
    match kind {
        HarnessKind::Claude | HarnessKind::Codex | HarnessKind::Gemini | HarnessKind::OpenCode => {
            match asset_type {
                AssetType::Skill => Some(base.join("skills").join(name)),
                AssetType::Agent => Some(base.join("agents").join(format!("{name}.md"))),
                AssetType::Mcp | AssetType::Plugin => None,
            }
        }
        HarnessKind::Cursor => match asset_type {
            AssetType::Skill => Some(base.join("rules").join(format!("{name}.mdc"))),
            AssetType::Agent => Some(base.join("rules").join(format!("agent-{name}.mdc"))),
            AssetType::Mcp | AssetType::Plugin => None,
        },
        HarnessKind::Windsurf | HarnessKind::Cline => match asset_type {
            AssetType::Skill => Some(base.join("rules").join(format!("{name}.md"))),
            AssetType::Agent => Some(base.join("rules").join(format!("agent-{name}.md"))),
            AssetType::Mcp | AssetType::Plugin => None,
        },
        HarnessKind::Copilot => match asset_type {
            AssetType::Skill => Some(
                base.join("instructions")
                    .join(format!("{name}.instructions.md")),
            ),
            AssetType::Agent => Some(base.join("agents").join(format!("{name}.agent.md"))),
            AssetType::Mcp | AssetType::Plugin => None,
        },
    }
}

fn mcp_config_path_for(kind: HarnessKind, base: &Path, scope: HarnessScope) -> PathBuf {
    let parent = base.parent().unwrap_or(base);
    match kind {
        HarnessKind::Claude => match scope {
            HarnessScope::Global => parent.join(".claude.json"),
            HarnessScope::Project => parent.join(".mcp.json"),
        },
        HarnessKind::Codex => base.join("config.toml"),
        HarnessKind::Cursor => base.join("mcp.json"),
        HarnessKind::Gemini => base.join("settings.json"),
        HarnessKind::OpenCode => match scope {
            HarnessScope::Global => base.join("opencode.json"),
            HarnessScope::Project => parent.join("opencode.json"),
        },
        HarnessKind::Windsurf => base.join("mcp_config.json"),
        HarnessKind::Cline => match scope {
            HarnessScope::Global => base
                .join("data")
                .join("settings")
                .join("cline_mcp_settings.json"),
            HarnessScope::Project => parent.join(".cline").join("mcp_settings.json"),
        },
        HarnessKind::Copilot => base.join("mcp-config.json"),
    }
}

fn backup_file_name(path: &Path) -> Option<String> {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

struct LinkHarnessAdapter {
    kind: HarnessKind,
}

/// Adapter for OpenCode (`~/.config/opencode` / `.opencode`), linking skills/agents and writing `opencode.json`.
struct OpenCodeAdapter;

/// Adapter for Cursor (`~/.cursor` / `.cursor`), rendering hashed `.mdc` rules and writing `mcp.json`.
struct CursorAdapter;

/// Adapter for Windsurf (`~/.codeium/windsurf` / `.windsurf`), rendering hashed `.md` rules and writing `mcp_config.json`.
struct WindsurfAdapter;

/// Adapter for Cline (`~/.cline` / `.clinerules`), rendering hashed `.md` rules and writing Cline MCP settings.
struct ClineAdapter;

/// Adapter for GitHub Copilot (`~/.copilot` / `.github`), rendering hashed `.instructions.md`/`.agent.md` files and writing `mcp-config.json`.
struct CopilotAdapter;

impl HarnessAdapter for LinkHarnessAdapter {
    fn kind(&self) -> HarnessKind {
        self.kind
    }

    fn default_root(&self) -> PathBuf {
        default_root_for(self.kind)
    }

    fn default_project_root(&self, project_root: &Path) -> PathBuf {
        default_project_root_for(self.kind, project_root)
    }

    fn asset_dest(
        &self,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        _name_collides: bool,
    ) -> Option<PathBuf> {
        asset_dest_for(self.kind, base, asset_type, name)
    }

    fn mcp_config_path_for_scope(&self, base: &Path, scope: HarnessScope) -> PathBuf {
        mcp_config_path_for(self.kind, base, scope)
    }

    fn inspect_asset(
        &self,
        ws: &Workspace,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        _name_collides: bool,
    ) -> LinkStatus {
        inspect_link_asset(self.kind, ws, base, asset_type, name)
    }

    fn sync_asset_with_options(
        &self,
        ws: &Workspace,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        _name_collides: bool,
        force: bool,
        copy_only: bool,
        apply: bool,
    ) -> Result<SyncAction, PeracError> {
        sync_link_asset(
            self.kind, ws, base, asset_type, name, force, copy_only, apply,
        )
    }

    fn register_mcp_in_scope(
        &self,
        base: &Path,
        scope: HarnessScope,
        spec: &McpServerSpec,
        apply: bool,
    ) -> Result<McpRegistrationStatus, PeracError> {
        let cfg = self.mcp_config_path_for_scope(base, scope);
        register_mcp_for(self.kind, &cfg, spec, apply)
    }

    fn inspect_mcp_in_scope(&self, base: &Path, scope: HarnessScope, name: &str) -> McpCheckState {
        let cfg = self.mcp_config_path_for_scope(base, scope);
        inspect_mcp_for(self.kind, &cfg, name)
    }
}

impl HarnessAdapter for OpenCodeAdapter {
    fn kind(&self) -> HarnessKind {
        HarnessKind::OpenCode
    }

    fn default_root(&self) -> PathBuf {
        default_root_for(HarnessKind::OpenCode)
    }

    fn default_project_root(&self, project_root: &Path) -> PathBuf {
        default_project_root_for(HarnessKind::OpenCode, project_root)
    }

    fn asset_dest(
        &self,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        _name_collides: bool,
    ) -> Option<PathBuf> {
        asset_dest_for(HarnessKind::OpenCode, base, asset_type, name)
    }

    fn mcp_config_path_for_scope(&self, base: &Path, scope: HarnessScope) -> PathBuf {
        mcp_config_path_for(HarnessKind::OpenCode, base, scope)
    }

    fn inspect_asset(
        &self,
        ws: &Workspace,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        _name_collides: bool,
    ) -> LinkStatus {
        inspect_link_asset(HarnessKind::OpenCode, ws, base, asset_type, name)
    }

    fn sync_asset_with_options(
        &self,
        ws: &Workspace,
        base: &Path,
        asset_type: AssetType,
        name: &str,
        _name_collides: bool,
        force: bool,
        copy_only: bool,
        apply: bool,
    ) -> Result<SyncAction, PeracError> {
        sync_link_asset(
            HarnessKind::OpenCode,
            ws,
            base,
            asset_type,
            name,
            force,
            copy_only,
            apply,
        )
    }

    fn register_mcp_in_scope(
        &self,
        base: &Path,
        scope: HarnessScope,
        spec: &McpServerSpec,
        apply: bool,
    ) -> Result<McpRegistrationStatus, PeracError> {
        let cfg = self.mcp_config_path_for_scope(base, scope);
        register_mcp_for(HarnessKind::OpenCode, &cfg, spec, apply)
    }

    fn inspect_mcp_in_scope(&self, base: &Path, scope: HarnessScope, name: &str) -> McpCheckState {
        let cfg = self.mcp_config_path_for_scope(base, scope);
        inspect_mcp_for(HarnessKind::OpenCode, &cfg, name)
    }
}

macro_rules! impl_generated_adapter {
    ($struct_name:ident, $kind:expr) => {
        impl HarnessAdapter for $struct_name {
            fn kind(&self) -> HarnessKind {
                $kind
            }

            fn default_root(&self) -> PathBuf {
                default_root_for($kind)
            }

            fn default_project_root(&self, project_root: &Path) -> PathBuf {
                default_project_root_for($kind, project_root)
            }

            fn asset_dest(
                &self,
                base: &Path,
                asset_type: AssetType,
                name: &str,
                _name_collides: bool,
            ) -> Option<PathBuf> {
                asset_dest_for($kind, base, asset_type, name)
            }

            fn mcp_config_path_for_scope(&self, base: &Path, scope: HarnessScope) -> PathBuf {
                mcp_config_path_for($kind, base, scope)
            }

            fn inspect_asset(
                &self,
                ws: &Workspace,
                base: &Path,
                asset_type: AssetType,
                name: &str,
                _name_collides: bool,
            ) -> LinkStatus {
                inspect_generated_asset($kind, ws, base, asset_type, name)
            }

            fn sync_asset_with_options(
                &self,
                ws: &Workspace,
                base: &Path,
                asset_type: AssetType,
                name: &str,
                _name_collides: bool,
                force: bool,
                _copy_only: bool,
                apply: bool,
            ) -> Result<SyncAction, PeracError> {
                sync_generated_asset($kind, ws, base, asset_type, name, force, apply)
            }

            fn register_mcp_in_scope(
                &self,
                base: &Path,
                scope: HarnessScope,
                spec: &McpServerSpec,
                apply: bool,
            ) -> Result<McpRegistrationStatus, PeracError> {
                let cfg = self.mcp_config_path_for_scope(base, scope);
                register_mcp_for($kind, &cfg, spec, apply)
            }

            fn inspect_mcp_in_scope(
                &self,
                base: &Path,
                scope: HarnessScope,
                name: &str,
            ) -> McpCheckState {
                let cfg = self.mcp_config_path_for_scope(base, scope);
                inspect_mcp_for($kind, &cfg, name)
            }
        }
    };
}

impl_generated_adapter!(CursorAdapter, HarnessKind::Cursor);
impl_generated_adapter!(WindsurfAdapter, HarnessKind::Windsurf);
impl_generated_adapter!(ClineAdapter, HarnessKind::Cline);
impl_generated_adapter!(CopilotAdapter, HarnessKind::Copilot);

fn inspect_link_asset(
    kind: HarnessKind,
    ws: &Workspace,
    base: &Path,
    asset_type: AssetType,
    name: &str,
) -> LinkStatus {
    let Some(dest) = asset_dest_for(kind, base, asset_type, name) else {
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

#[allow(clippy::too_many_arguments)]
fn sync_link_asset(
    kind: HarnessKind,
    ws: &Workspace,
    base: &Path,
    asset_type: AssetType,
    name: &str,
    force: bool,
    copy_only: bool,
    apply: bool,
) -> Result<SyncAction, PeracError> {
    let asset_path = Catalog::path_of(asset_type, name);
    let Some(dest) = asset_dest_for(kind, base, asset_type, name) else {
        return Err(PeracError::Validation(format!(
            "{kind} has no destination for {asset_path}"
        )));
    };
    let repo_path = ws.confine(&asset_path)?;
    let is_dir = asset_type == AssetType::Skill;
    let state = classify_link(ws, &dest, &repo_path);

    if copy_only {
        return sync_copy_only_asset(
            kind,
            &asset_path,
            &repo_path,
            &dest,
            is_dir,
            force,
            apply,
            state,
        );
    }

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
            harness: kind,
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
                    harness: kind,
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
                    harness: kind,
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
                    harness: kind,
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
                harness: kind,
                asset: asset_path,
                action: "skip (orphan)".to_string(),
                applied: false,
                backup: None,
            });
        }
    };

    Ok(SyncAction {
        harness: kind,
        asset: asset_path,
        action,
        applied: true,
        backup,
    })
}

#[allow(clippy::too_many_arguments)]
fn sync_copy_only_asset(
    kind: HarnessKind,
    asset_path: &str,
    repo_path: &Path,
    dest: &Path,
    is_dir: bool,
    force: bool,
    apply: bool,
    state: LinkStatus,
) -> Result<SyncAction, PeracError> {
    if !apply {
        let planned = match state {
            LinkStatus::Missing | LinkStatus::Dangling { .. } => "would copy",
            LinkStatus::Copy { drifted: false } => "skip (up to date)",
            LinkStatus::Copy { drifted: true } => {
                if force {
                    "would backup and copy"
                } else {
                    "skip (drifted copy)"
                }
            }
            LinkStatus::Linked { .. } => {
                if force {
                    "would replace link with copy"
                } else {
                    "skip (linked)"
                }
            }
            LinkStatus::Foreign { .. } => {
                if force {
                    "would replace foreign link with copy"
                } else {
                    "skip (foreign link)"
                }
            }
            LinkStatus::Orphan => "skip (orphan)",
        };
        return Ok(SyncAction {
            harness: kind,
            asset: asset_path.to_string(),
            action: planned.to_string(),
            applied: false,
            backup: None,
        });
    }

    let mut backup = None;
    let action = match state {
        LinkStatus::Copy { drifted: false } => {
            return Ok(SyncAction {
                harness: kind,
                asset: asset_path.to_string(),
                action: "skip (up to date)".to_string(),
                applied: false,
                backup: None,
            });
        }
        LinkStatus::Missing => {
            copy_asset_tree(repo_path, dest, is_dir)?;
            "copied"
        }
        LinkStatus::Dangling { .. } => {
            remove_link_only(dest)?;
            copy_asset_tree(repo_path, dest, is_dir)?;
            "copied"
        }
        LinkStatus::Linked { .. } | LinkStatus::Foreign { .. } => {
            if !force {
                let msg = if matches!(state, LinkStatus::Linked { .. }) {
                    "skip (linked)"
                } else {
                    "skip (foreign link)"
                };
                return Ok(SyncAction {
                    harness: kind,
                    asset: asset_path.to_string(),
                    action: msg.to_string(),
                    applied: false,
                    backup: None,
                });
            }
            remove_link_only(dest)?;
            copy_asset_tree(repo_path, dest, is_dir)?;
            "copied"
        }
        LinkStatus::Copy { drifted: true } => {
            if !force {
                return Ok(SyncAction {
                    harness: kind,
                    asset: asset_path.to_string(),
                    action: "skip (drifted copy)".to_string(),
                    applied: false,
                    backup: None,
                });
            }
            backup = backup_existing_dest(dest)?;
            copy_asset_tree(repo_path, dest, is_dir)?;
            "copied"
        }
        LinkStatus::Orphan => {
            return Ok(SyncAction {
                harness: kind,
                asset: asset_path.to_string(),
                action: "skip (orphan)".to_string(),
                applied: false,
                backup: None,
            });
        }
    };

    Ok(SyncAction {
        harness: kind,
        asset: asset_path.to_string(),
        action: action.to_string(),
        applied: true,
        backup,
    })
}

fn copy_asset_tree(src: &Path, dest: &Path, is_dir: bool) -> Result<(), PeracError> {
    if !is_dir {
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        fs::copy(src, dest)?;
        return Ok(());
    }

    let canon_root = fs::canonicalize(src)?;
    let mut visited = HashSet::from([canon_root.clone()]);
    if let Err(err) = copy_dir_confined(&canon_root, &canon_root, dest, &mut visited) {
        let _ = fs::remove_dir_all(dest);
        return Err(err);
    }
    Ok(())
}

fn copy_dir_confined(
    src_root_canon: &Path,
    src: &Path,
    dest: &Path,
    visited: &mut HashSet<PathBuf>,
) -> Result<(), PeracError> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let src_item = entry.path();
        let dest_item = dest.join(entry.file_name());

        if file_type.is_symlink() || file_type.is_dir() {
            let canon = fs::canonicalize(&src_item)?;
            if !canon.starts_with(src_root_canon) {
                return Err(PeracError::PathConfinement(src_item.display().to_string()));
            }
            if canon.is_dir() {
                if !visited.insert(canon.clone()) {
                    return Err(PeracError::Validation(format!(
                        "cyclic symlink detected at \"{}\"",
                        src_item.display()
                    )));
                }
                let res = copy_dir_confined(src_root_canon, &canon, &dest_item, visited);
                visited.remove(&canon);
                res?;
            } else if canon.is_file() {
                fs::copy(&canon, &dest_item)?;
            }
        } else if file_type.is_file() {
            fs::copy(&src_item, &dest_item)?;
        }
    }
    Ok(())
}

fn inspect_generated_asset(
    kind: HarnessKind,
    ws: &Workspace,
    base: &Path,
    asset_type: AssetType,
    name: &str,
) -> LinkStatus {
    let Some(dest) = asset_dest_for(kind, base, asset_type, name) else {
        return LinkStatus::Missing;
    };
    let meta = match fs::symlink_metadata(&dest) {
        Ok(meta) => meta,
        Err(_) => return LinkStatus::Missing,
    };
    let Ok(Some(expected)) = render_generated_asset(ws, kind, asset_type, name) else {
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

fn sync_generated_asset(
    kind: HarnessKind,
    ws: &Workspace,
    base: &Path,
    asset_type: AssetType,
    name: &str,
    force: bool,
    apply: bool,
) -> Result<SyncAction, PeracError> {
    let asset_path = Catalog::path_of(asset_type, name);
    let Some(dest) = asset_dest_for(kind, base, asset_type, name) else {
        return Err(PeracError::Validation(format!(
            "{kind} has no destination for {asset_path}"
        )));
    };
    let expected = render_generated_asset(ws, kind, asset_type, name)?
        .ok_or_else(|| PeracError::Validation(format!("{kind} cannot render {asset_path}")))?;
    let status = inspect_generated_asset(kind, ws, base, asset_type, name);

    if !apply {
        let planned = match status {
            LinkStatus::Missing => "would write",
            LinkStatus::Linked { .. } => "skip (up to date)",
            LinkStatus::Copy { .. } | LinkStatus::Dangling { .. } | LinkStatus::Foreign { .. } => {
                if force {
                    "would backup and update"
                } else {
                    "skip (drifted)"
                }
            }
            LinkStatus::Orphan => "skip (orphan)",
        };
        return Ok(SyncAction {
            harness: kind,
            asset: asset_path,
            action: planned.to_string(),
            applied: false,
            backup: None,
        });
    }

    match status {
        LinkStatus::Linked { .. } => Ok(SyncAction {
            harness: kind,
            asset: asset_path,
            action: "skip (up to date)".to_string(),
            applied: false,
            backup: None,
        }),
        LinkStatus::Missing => {
            write_generated_file(&dest, &expected)?;
            Ok(SyncAction {
                harness: kind,
                asset: asset_path,
                action: "written".to_string(),
                applied: true,
                backup: None,
            })
        }
        LinkStatus::Copy { .. } | LinkStatus::Dangling { .. } | LinkStatus::Foreign { .. } => {
            if !force {
                return Ok(SyncAction {
                    harness: kind,
                    asset: asset_path,
                    action: "skip (drifted)".to_string(),
                    applied: false,
                    backup: None,
                });
            }
            let backup = backup_existing_dest(&dest)?;
            write_generated_file(&dest, &expected)?;
            Ok(SyncAction {
                harness: kind,
                asset: asset_path,
                action: "updated".to_string(),
                applied: true,
                backup,
            })
        }
        LinkStatus::Orphan => Ok(SyncAction {
            harness: kind,
            asset: asset_path,
            action: "skip (orphan)".to_string(),
            applied: false,
            backup: None,
        }),
    }
}

pub(crate) fn write_generated_file(dest: &Path, content: &str) -> Result<(), PeracError> {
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

fn register_mcp_for(
    kind: HarnessKind,
    config_path: &Path,
    spec: &McpServerSpec,
    apply: bool,
) -> Result<McpRegistrationStatus, PeracError> {
    match kind {
        HarnessKind::Codex => register_toml_mcp(kind, config_path, spec, apply),
        HarnessKind::OpenCode => {
            let mut command = Vec::with_capacity(1 + spec.args.len());
            command.push(spec.command.clone());
            command.extend(spec.args.iter().cloned());
            let mut entry = serde_json::json!({
                "type": "local",
                "command": command,
            });
            if !spec.env.is_empty()
                && let Some(obj) = entry.as_object_mut()
            {
                obj.insert("environment".to_string(), serde_json::to_value(&spec.env)?);
            }
            register_json_mcp_entry(kind, config_path, "mcp", &spec.name, entry, apply)
        }
        HarnessKind::Copilot => {
            let mut entry = serde_json::json!({
                "type": "stdio",
                "command": spec.command,
                "args": spec.args,
            });
            if !spec.env.is_empty()
                && let Some(obj) = entry.as_object_mut()
            {
                obj.insert("env".to_string(), serde_json::to_value(&spec.env)?);
            }
            register_json_mcp_entry(kind, config_path, "servers", &spec.name, entry, apply)
        }
        HarnessKind::Claude
        | HarnessKind::Cursor
        | HarnessKind::Gemini
        | HarnessKind::Windsurf
        | HarnessKind::Cline => {
            let mut entry = serde_json::json!({
                "command": spec.command,
                "args": spec.args,
            });
            if !spec.env.is_empty()
                && let Some(obj) = entry.as_object_mut()
            {
                obj.insert("env".to_string(), serde_json::to_value(&spec.env)?);
            }
            register_json_mcp_entry(kind, config_path, "mcpServers", &spec.name, entry, apply)
        }
    }
}

fn inspect_mcp_for(kind: HarnessKind, config_path: &Path, name: &str) -> McpCheckState {
    match kind {
        HarnessKind::Codex => inspect_toml_mcp(config_path, name),
        HarnessKind::OpenCode => inspect_json_mcp_key(config_path, "mcp", name),
        HarnessKind::Copilot => inspect_json_mcp_key(config_path, "servers", name),
        HarnessKind::Claude
        | HarnessKind::Cursor
        | HarnessKind::Gemini
        | HarnessKind::Windsurf
        | HarnessKind::Cline => inspect_json_mcp_key(config_path, "mcpServers", name),
    }
}

fn register_json_mcp_entry(
    kind: HarnessKind,
    config_path: &Path,
    top_key: &str,
    server_name: &str,
    entry: serde_json::Value,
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
        .entry(top_key)
        .or_insert_with(|| serde_json::json!({}));
    let servers = servers_val.as_object_mut().ok_or_else(|| {
        PeracError::Validation(format!(
            "{}: \"{top_key}\" must be a JSON object",
            config_path.display()
        ))
    })?;

    let existed_entry = servers.contains_key(server_name);
    if servers.get(server_name) == Some(&entry) {
        return Ok(McpRegistrationStatus {
            harness: kind,
            name: server_name.to_string(),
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
            name: server_name.to_string(),
            action: planned.to_string(),
            applied: false,
            backup: None,
        });
    }

    servers.insert(server_name.to_string(), entry);
    let mut rendered = serde_json::to_string_pretty(&root)?;
    rendered.push('\n');
    let backup = write_config_with_backup(config_path, existed_file, &rendered)?;

    Ok(McpRegistrationStatus {
        harness: kind,
        name: server_name.to_string(),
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

fn inspect_json_mcp_key(config_path: &Path, top_key: &str, name: &str) -> McpCheckState {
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
    let Some(servers) = obj.get(top_key) else {
        return McpCheckState::NotRegistered;
    };
    let Some(servers_obj) = servers.as_object() else {
        return McpCheckState::InvalidConfig {
            reason: format!("\"{top_key}\" is not an object"),
        };
    };
    match servers_obj.get(name) {
        Some(entry) if entry.is_object() => McpCheckState::Registered,
        Some(_) => McpCheckState::InvalidConfig {
            reason: format!("{top_key}.{name} is not an object"),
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
