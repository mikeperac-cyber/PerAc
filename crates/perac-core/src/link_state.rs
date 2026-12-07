use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{PeracError, Workspace};

/// Observed filesystem state of a harness link or copy relative to a workspace asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum LinkStatus {
    Linked { target: String },
    Missing,
    Dangling { target: String },
    Foreign { target: String },
    Copy { drifted: bool },
    Orphan,
}

/// Computes a lowercase hex SHA-256 digest of raw bytes.
pub fn bytes_hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Computes a deterministic SHA-256 digest over a file or directory tree (sorted relative paths + bytes).
pub fn tree_hash(target: &Path) -> Result<String, PeracError> {
    let meta = fs::metadata(target)?;
    if meta.is_file() {
        let bytes = fs::read(target)?;
        return Ok(bytes_hash(&bytes));
    }
    if !meta.is_dir() {
        return Err(PeracError::Validation(format!(
            "cannot hash non-file, non-directory path \"{}\"",
            target.display()
        )));
    }

    let mut hasher = Sha256::new();
    hash_dir_recursive(target, target, &mut hasher)?;
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

fn hash_dir_recursive(root: &Path, current: &Path, hasher: &mut Sha256) -> Result<(), PeracError> {
    let mut entries: Vec<_> = fs::read_dir(current)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let path = entry.path();
        let meta = fs::metadata(&path)?;
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");

        if meta.is_dir() {
            hasher.update(b"D\0");
            hasher.update(rel.as_bytes());
            hasher.update(b"\0");
            hash_dir_recursive(root, &path, hasher)?;
        } else if meta.is_file() {
            let bytes = fs::read(&path)?;
            hasher.update(b"F\0");
            hasher.update(rel.as_bytes());
            hasher.update(b"\0");
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(&bytes);
        }
    }
    Ok(())
}

/// Strips Windows verbatim prefixes (`\\?\`, `\\?\UNC\`, `\??\`), cleans trailing separators,
/// and lexically normalizes `.` and `..` components.
pub fn normalize_link_target(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let (stripped, had_verbatim) = strip_verbatim_str(&raw);

    if is_windows_style_path(&stripped, had_verbatim) {
        return normalize_windows_like_path(&stripped);
    }
    normalize_native_path(Path::new(&stripped))
}

fn strip_verbatim_str(raw: &str) -> (String, bool) {
    if let Some(rest) = raw
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| raw.strip_prefix(r"\??\UNC\"))
    {
        (format!(r"\\{rest}"), true)
    } else if let Some(rest) = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix(r"\??\"))
    {
        (rest.to_string(), true)
    } else {
        (raw.to_string(), false)
    }
}

fn is_windows_style_path(s: &str, had_verbatim: bool) -> bool {
    let bytes = s.as_bytes();
    let has_drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let has_unc = s.starts_with(r"\\");
    cfg!(windows) || had_verbatim || has_drive || has_unc
}

fn normalize_native_path(path: &Path) -> PathBuf {
    #[derive(Clone)]
    enum Seg {
        Root,
        Parent,
        Normal(std::ffi::OsString),
    }

    let mut stack: Vec<Seg> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(_) => {}
            Component::RootDir => stack.push(Seg::Root),
            Component::CurDir => {}
            Component::ParentDir => match stack.last() {
                Some(Seg::Normal(_)) => {
                    stack.pop();
                }
                Some(Seg::Root) => {}
                _ => stack.push(Seg::Parent),
            },
            Component::Normal(part) => stack.push(Seg::Normal(part.to_os_string())),
        }
    }

    let mut out = PathBuf::new();
    for seg in stack {
        match seg {
            Seg::Root => out.push(std::path::MAIN_SEPARATOR_STR),
            Seg::Parent => out.push(".."),
            Seg::Normal(part) => out.push(part),
        }
    }
    if out.as_os_str().is_empty() && !path.as_os_str().is_empty() {
        return PathBuf::from(".");
    }
    out
}

fn normalize_windows_like_path(raw: &str) -> PathBuf {
    let bytes = raw.as_bytes();
    let (prefix, rest) = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = &raw[..2];
        let after = &raw[2..];
        let has_root = after.starts_with('\\') || after.starts_with('/');
        let rest = after.trim_start_matches(['\\', '/']);
        if has_root {
            (format!(r"{drive}\"), rest)
        } else {
            (drive.to_string(), rest)
        }
    } else if let Some(after) = raw.strip_prefix(r"\\") {
        let trimmed = after.trim_start_matches(['\\', '/']);
        let (server, after_srv) = trimmed.split_once(['\\', '/']).unwrap_or((trimmed, ""));
        let after_srv = after_srv.trim_start_matches(['\\', '/']);
        let (share, rest) = after_srv.split_once(['\\', '/']).unwrap_or((after_srv, ""));
        if !server.is_empty() && !share.is_empty() {
            (
                format!(r"\\{server}\{share}\"),
                rest.trim_start_matches(['\\', '/']),
            )
        } else {
            (r"\\".to_string(), trimmed)
        }
    } else if raw.starts_with(['\\', '/']) {
        (r"\".to_string(), raw.trim_start_matches(['\\', '/']))
    } else {
        (String::new(), raw)
    };

    let has_root = prefix.ends_with('\\');
    let mut stack: Vec<&str> = Vec::new();
    for seg in rest.split(['\\', '/']) {
        match seg {
            "" | "." => {}
            ".." => match stack.last() {
                Some(&last) if last != ".." => {
                    stack.pop();
                }
                _ if has_root => {}
                _ => stack.push(".."),
            },
            normal => stack.push(normal),
        }
    }

    let mut out = prefix;
    for (idx, seg) in stack.iter().enumerate() {
        if idx > 0 || (!out.is_empty() && !out.ends_with('\\') && !out.ends_with(':')) {
            out.push('\\');
        }
        out.push_str(seg);
    }
    if out.is_empty() && !raw.is_empty() {
        out.push('.');
    }
    PathBuf::from(out)
}

/// Checks whether `meta` at `path` represents a symlink or Windows NTFS junction.
pub(crate) fn is_link_or_junction(path: &Path, meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return fs::read_link(path).is_ok();
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
    false
}

/// Returns `true` if `path` is inside `base` after normalization (case-insensitive on Windows).
pub(crate) fn path_starts_with(path: &Path, base: &Path) -> bool {
    let norm_path = normalize_link_target(path);
    let norm_base = normalize_link_target(base);

    #[cfg(windows)]
    {
        let p_parts: Vec<String> = norm_path
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect();
        let b_parts: Vec<String> = norm_base
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect();
        p_parts.len() >= b_parts.len() && p_parts[..b_parts.len()] == b_parts[..]
    }
    #[cfg(not(windows))]
    {
        norm_path.starts_with(&norm_base)
    }
}

/// Returns `true` if `a` and `b` denote the same path after normalization (case-insensitive on Windows).
pub(crate) fn same_normalized_path(a: &Path, b: &Path) -> bool {
    path_starts_with(a, b) && path_starts_with(b, a)
}

/// Returns `true` if `target` resolves inside `ws.canonical_root()` or `ws.root()`.
pub(crate) fn target_inside_workspace(ws: &Workspace, target: &Path) -> bool {
    path_starts_with(target, ws.canonical_root()) || path_starts_with(target, ws.root())
}

fn resolve_raw_link_target(link_path: &Path, raw: &Path) -> PathBuf {
    let joined = if raw.is_relative() {
        link_path
            .parent()
            .map(|parent| parent.join(raw))
            .unwrap_or_else(|| raw.to_path_buf())
    } else {
        raw.to_path_buf()
    };
    normalize_link_target(&joined)
}

fn format_external_target(path: &Path) -> String {
    normalize_link_target(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Classifies a harness destination path relative to the canonical repository asset path.
pub fn classify_link(ws: &Workspace, link_path: &Path, repo_path: &Path) -> LinkStatus {
    let meta = match fs::symlink_metadata(link_path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return LinkStatus::Missing,
        Err(_) => return LinkStatus::Missing,
    };

    if is_link_or_junction(link_path, &meta) {
        let Ok(raw) = fs::read_link(link_path) else {
            return LinkStatus::Dangling {
                target: "(unreadable)".to_string(),
            };
        };
        let resolved_raw = resolve_raw_link_target(link_path, &raw);
        let Ok(real) = fs::canonicalize(link_path) else {
            let display = if target_inside_workspace(ws, &resolved_raw) {
                ws.rel(&resolved_raw)
            } else {
                format_external_target(&resolved_raw)
            };
            return LinkStatus::Dangling { target: display };
        };

        let norm_real = normalize_link_target(&real);
        if !target_inside_workspace(ws, &norm_real) {
            return LinkStatus::Foreign {
                target: format_external_target(&norm_real),
            };
        }
        if !real.exists() {
            return LinkStatus::Dangling {
                target: ws.rel(&norm_real),
            };
        }
        return LinkStatus::Linked {
            target: ws.rel(&norm_real),
        };
    }

    if !repo_path.exists() {
        return LinkStatus::Orphan;
    }

    let drifted = match (tree_hash(link_path), tree_hash(repo_path)) {
        (Ok(left), Ok(right)) => left != right,
        _ => true,
    };
    LinkStatus::Copy { drifted }
}

/// Removes only a symlink or Windows junction without touching the target directory's contents.
pub(crate) fn remove_link_only(path: &Path) -> Result<(), PeracError> {
    #[cfg(windows)]
    {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(_) => {
                fs::remove_dir(path)?;
                Ok(())
            }
        }
    }
    #[cfg(not(windows))]
    {
        fs::remove_file(path)?;
        Ok(())
    }
}

/// Returns `true` if `err` represents Windows `ERROR_PRIVILEGE_NOT_HELD` (os error 1314).
pub(crate) fn is_windows_privilege_error(err: &PeracError) -> bool {
    match err {
        PeracError::Io(io_err) => io_err.raw_os_error() == Some(1314),
        PeracError::Other(msg) => {
            msg.contains("ERROR_PRIVILEGE_NOT_HELD") || msg.contains("os error 1314")
        }
        _ => false,
    }
}

/// Creates a link from `dest` pointing to `src`, creating parent directories first.
///
/// On Windows, uses unprivileged NTFS directory junctions for directories and `symlink_file`
/// for files (returning an actionable Developer Mode error on `ERROR_PRIVILEGE_NOT_HELD` / 1314).
pub fn create_link(src: &Path, dest: &Path, is_dir: bool) -> Result<(), PeracError> {
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let abs_src = if src.exists() {
        fs::canonicalize(src)?
    } else if src.is_absolute() {
        src.to_path_buf()
    } else {
        std::env::current_dir()?.join(src)
    };
    let clean_src = normalize_link_target(&abs_src);

    #[cfg(windows)]
    {
        if is_dir {
            junction::create(&clean_src, dest).map_err(|err| {
                PeracError::Other(format!(
                    "failed to create directory junction {} -> {}: {err}",
                    dest.display(),
                    clean_src.display()
                ))
            })?;
        } else {
            std::os::windows::fs::symlink_file(&clean_src, dest).map_err(|err| {
                if err.raw_os_error() == Some(1314) {
                    PeracError::Other(format!(
                        "cannot create file symlink {} -> {}: Windows Developer Mode or administrator privilege is required (ERROR_PRIVILEGE_NOT_HELD / os error 1314); enable Developer Mode in Windows Settings -> System -> For developers",
                        dest.display(),
                        clean_src.display()
                    ))
                } else {
                    PeracError::Io(err)
                }
            })?;
        }
        Ok(())
    }

    #[cfg(unix)]
    {
        let _ = is_dir;
        std::os::unix::fs::symlink(&clean_src, dest)?;
        Ok(())
    }
}

/// Computes a timestamped backup path `<name>.bak-<YYYY-MM-DDTHH-MM-SS>` with a numeric suffix
/// if that backup path already exists.
pub fn backup_path(target: &Path) -> PathBuf {
    let stamp = Utc::now().format("%Y-%m-%dT%H-%M-%S").to_string();
    let parent = target.parent();
    let file_name = target
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "backup".to_string());

    let make_candidate = |suffix: Option<usize>| -> PathBuf {
        let name = match suffix {
            None => format!("{file_name}.bak-{stamp}"),
            Some(idx) => format!("{file_name}.bak-{stamp}-{idx}"),
        };
        match parent {
            Some(dir) if !dir.as_os_str().is_empty() => dir.join(name),
            _ => PathBuf::from(name),
        }
    };

    let first = make_candidate(None);
    if fs::symlink_metadata(&first).is_err() {
        return first;
    }

    let mut idx = 1usize;
    loop {
        let candidate = make_candidate(Some(idx));
        if fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
        idx += 1;
    }
}
