use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use crate::PeracError;

/// Supported harness target identifiers across PerAc.
pub const HARNESS_NAMES: &[&str] = &["claude", "codex", "cursor", "gemini"];

/// A configured PerAc workspace rooted at a local directory.
#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
    canonical_root: PathBuf,
}

impl Workspace {
    /// Opens an existing workspace directory.
    pub fn open(root: PathBuf) -> Result<Workspace, PeracError> {
        if !root.exists() {
            return Err(PeracError::Validation(format!(
                "workspace path \"{}\" does not exist",
                root.display()
            )));
        }
        if !root.is_dir() {
            return Err(PeracError::Validation(format!(
                "workspace path \"{}\" is not a directory",
                root.display()
            )));
        }
        let canonical_root = fs::canonicalize(&root)?;
        let stored_root = if root.is_absolute() {
            root
        } else {
            strip_verbatim(&canonical_root)
        };
        Ok(Self {
            root: stored_root,
            canonical_root,
        })
    }

    /// Returns the workspace root path.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the canonical workspace root path.
    pub fn canonical_root(&self) -> &Path {
        &self.canonical_root
    }

    /// Resolves the workspace root from explicit flag, `PERAC_WORKSPACE`, or `~/.perac`.
    pub fn resolve_default(explicit: Option<PathBuf>) -> PathBuf {
        if let Some(path) = explicit {
            return path;
        }
        if let Ok(env_ws) = std::env::var("PERAC_WORKSPACE") {
            let trimmed = env_ws.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".perac")
    }

    /// Converts a path inside the workspace into a forward-slash normalized relative path.
    pub fn rel(&self, abs: &Path) -> String {
        let stripped = abs
            .strip_prefix(&self.root)
            .ok()
            .or_else(|| abs.strip_prefix(&self.canonical_root).ok());

        if let Some(rel) = stripped {
            return normalize_slashes(rel);
        }

        let clean_abs = strip_verbatim(abs);
        let clean_root = strip_verbatim(&self.root);
        let clean_canon = strip_verbatim(&self.canonical_root);

        if let Ok(rel) = clean_abs
            .strip_prefix(&clean_root)
            .or_else(|_| clean_abs.strip_prefix(&clean_canon))
        {
            return normalize_slashes(rel);
        }

        if let Ok(canon_abs) = fs::canonicalize(abs)
            && let Ok(rel) = canon_abs.strip_prefix(&self.canonical_root)
        {
            return normalize_slashes(rel);
        }

        normalize_slashes(&clean_abs)
    }

    /// Resolves a workspace-relative path and guarantees it cannot escape the workspace root.
    pub fn confine(&self, rel: &str) -> Result<PathBuf, PeracError> {
        if rel.is_empty() || rel.trim().is_empty() || rel.starts_with('-') || rel.contains('\0') {
            return Err(PeracError::PathConfinement(rel.to_string()));
        }
        if rel.starts_with('/') || rel.starts_with('\\') || has_windows_drive_prefix(rel) {
            return Err(PeracError::PathConfinement(rel.to_string()));
        }

        for component in Path::new(rel).components() {
            match component {
                Component::Prefix(_) | Component::RootDir | Component::ParentDir => {
                    return Err(PeracError::PathConfinement(rel.to_string()));
                }
                Component::CurDir | Component::Normal(_) => {}
            }
        }

        let mut normal_parts = Vec::new();
        for segment in rel.split(['/', '\\']) {
            if segment == ".." {
                return Err(PeracError::PathConfinement(rel.to_string()));
            }
            if segment.is_empty() || segment == "." {
                continue;
            }
            normal_parts.push(segment);
        }

        if normal_parts.is_empty() {
            return Err(PeracError::PathConfinement(rel.to_string()));
        }

        let mut cur = self.root.clone();
        for part in &normal_parts {
            cur.push(part);
            match fs::symlink_metadata(&cur) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        match fs::canonicalize(&cur) {
                            Ok(canon) => {
                                if !canon.starts_with(&self.canonical_root) {
                                    return Err(PeracError::PathConfinement(rel.to_string()));
                                }
                            }
                            Err(_) => {
                                let target = fs::read_link(&cur)
                                    .map_err(|_| PeracError::PathConfinement(rel.to_string()))?;
                                if !symlink_target_stays_inside(&cur, &target, &self.canonical_root)
                                {
                                    return Err(PeracError::PathConfinement(rel.to_string()));
                                }
                            }
                        }
                    } else if let Ok(canon) = fs::canonicalize(&cur)
                        && !canon.starts_with(&self.canonical_root)
                    {
                        return Err(PeracError::PathConfinement(rel.to_string()));
                    }
                }
                Err(err) if err.kind() == ErrorKind::NotFound => break,
                Err(err) => return Err(PeracError::Io(err)),
            }
        }

        let mut out = self.root.clone();
        for part in normal_parts {
            out.push(part);
        }
        Ok(out)
    }
}

/// Parses leading YAML-like `---\n...\n---` flat `key: value` frontmatter.
pub fn parse_frontmatter(text: &str) -> Option<BTreeMap<String, String>> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut lines = text.split('\n').map(|line| line.trim_end_matches('\r'));
    if lines.next()? != "---" {
        return None;
    }

    let mut body = Vec::new();
    let mut closed = false;
    for line in lines {
        if line == "---" {
            closed = true;
            break;
        }
        body.push(line);
    }

    if !closed {
        return None;
    }

    let mut data = BTreeMap::new();
    for line in body {
        let Some((key, raw_value)) = line.split_once(':') else {
            continue;
        };
        if key.is_empty()
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            continue;
        }
        let value = raw_value.trim();
        if value.is_empty() || value.starts_with('#') {
            continue;
        }
        let unquoted = strip_matching_quotes(value);
        data.insert(key.to_string(), unquoted.to_string());
    }
    Some(data)
}

fn strip_matching_quotes(value: &str) -> &str {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn strip_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

fn normalize_slashes(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    parts.join("/")
}

fn symlink_target_stays_inside(link_path: &Path, target: &Path, canonical_root: &Path) -> bool {
    let clean_root = strip_verbatim(canonical_root);
    let candidate = if target.is_absolute() {
        strip_verbatim(target)
    } else {
        let parent_canon = link_path
            .parent()
            .and_then(|p| fs::canonicalize(p).ok())
            .map(|p| strip_verbatim(&p))
            .unwrap_or_else(|| clean_root.clone());
        parent_canon.join(strip_verbatim(target))
    };

    let Some(normalized) = lexical_normalize(&candidate) else {
        return false;
    };
    normalized.starts_with(&clean_root)
}

fn lexical_normalize(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::Normal(s) => out.push(s),
        }
    }
    Some(out)
}
