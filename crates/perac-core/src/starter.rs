use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::link_state::{is_link_or_junction, same_normalized_path};
use crate::{PeracError, Workspace};

include!(concat!(env!("OUT_DIR"), "/starter_manifest.rs"));

const WORKSPACE_SUBDIRS: &[&str] = &[
    "skills",
    "agents",
    "profiles",
    "evals/tasks",
    "evals/routes",
    "evals/results",
];

pub(crate) const EMPTY_INDEX_MD: &str = "\
# Index

Every asset in this workspace, one row each.

| Type | Name | Path | What it's for | Harnesses | Status |
| ---- | ---- | ---- | ------------- | --------- | ------ |
";

/// Summary of files created or left untouched when initializing a workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitResult {
    pub created: Vec<String>,
    pub skipped: Vec<String>,
}

/// Result of inspecting or configuring a workspace's git pre-commit hook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookConfigReport {
    pub ok: bool,
    pub enabled: bool,
    pub applied: bool,
    pub status: String,
}

/// Creates a PerAc workspace at `dest` (if missing) and returns the opened [`Workspace`].
///
/// When `use_starter` is `true`, materializes the compile-time embedded `templates/starter/`
/// workspace without clobbering existing files. When `use_starter` is `false`, scaffolds empty
/// standard directories and a minimal `INDEX.md` if absent.
pub fn init_workspace(dest: &Path, use_starter: bool) -> Result<Workspace, PeracError> {
    let (ws, _) = init_workspace_detailed(dest, use_starter)?;
    Ok(ws)
}

/// Initializes a workspace like [`init_workspace`] and returns lists of created and skipped files.
pub fn init_workspace_detailed(
    dest: &Path,
    use_starter: bool,
) -> Result<(Workspace, InitResult), PeracError> {
    if dest.exists() && !dest.is_dir() {
        return Err(PeracError::Validation(format!(
            "workspace path \"{}\" exists and is not a directory",
            dest.display()
        )));
    }

    fs::create_dir_all(dest)?;
    for sub in WORKSPACE_SUBDIRS {
        let mut dir = dest.to_path_buf();
        for seg in sub.split('/') {
            dir.push(seg);
        }
        fs::create_dir_all(&dir)?;
    }

    let ws = Workspace::open(dest.to_path_buf())?;
    let mut created = Vec::new();
    let mut skipped = Vec::new();

    if use_starter {
        for &(rel, bytes) in STARTER_FILES {
            write_if_absent(&ws, rel, bytes, &mut created, &mut skipped)?;
        }
    } else {
        write_if_absent(
            &ws,
            "INDEX.md",
            EMPTY_INDEX_MD.as_bytes(),
            &mut created,
            &mut skipped,
        )?;
    }

    Ok((ws, InitResult { created, skipped }))
}

/// Checks or configures a `hooks/pre-commit` script (`perac check --quiet`) and
/// `core.hooksPath = hooks` when `ws` is itself the root of a git repository.
///
/// Dry-run unless `apply` is `true`. Refuses to mutate parent/ancestor repositories or
/// follow symlinks at `hooks/pre-commit`.
pub fn configure_git_hook(ws: &Workspace, apply: bool) -> HookConfigReport {
    let top_out = match Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(ws.root())
        .output()
    {
        Ok(out) if out.status.success() => out,
        _ => {
            return HookConfigReport {
                ok: true,
                enabled: false,
                applied: false,
                status: "not a git repository — skipping pre-commit hook".to_string(),
            };
        }
    };

    let raw_top = String::from_utf8_lossy(&top_out.stdout).trim().to_string();
    let is_repo_root = !raw_top.is_empty()
        && fs::canonicalize(Path::new(&raw_top))
            .is_ok_and(|canon_top| same_normalized_path(&canon_top, ws.canonical_root()));

    if !is_repo_root {
        return HookConfigReport {
            ok: true,
            enabled: false,
            applied: false,
            status: "workspace is inside a parent git repository (not repo root) — skipping pre-commit hook".to_string(),
        };
    }

    let hooks_path = Command::new("git")
        .args(["config", "--get", "core.hooksPath"])
        .current_dir(ws.root())
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default();

    if !hooks_path.is_empty() && hooks_path != "hooks" {
        return HookConfigReport {
            ok: true,
            enabled: false,
            applied: false,
            status: format!("core.hooksPath is \"{hooks_path}\" — leaving it alone"),
        };
    }

    let hook_rel = "hooks/pre-commit";
    let hook_abs = match ws.confine(hook_rel) {
        Ok(p) => p,
        Err(err) => {
            return HookConfigReport {
                ok: false,
                enabled: false,
                applied: false,
                status: format!("failed to resolve {hook_rel}: {err}"),
            };
        }
    };

    let hook_exists = match fs::symlink_metadata(&hook_abs) {
        Ok(meta) => {
            if is_link_or_junction(&hook_abs, &meta) {
                return HookConfigReport {
                    ok: false,
                    enabled: false,
                    applied: false,
                    status: format!("{hook_rel} is a symlink — refusing to follow or overwrite it"),
                };
            }
            if !meta.is_file() {
                return HookConfigReport {
                    ok: false,
                    enabled: false,
                    applied: false,
                    status: format!("{hook_rel} exists and is not a regular file"),
                };
            }
            true
        }
        Err(err) if err.kind() == ErrorKind::NotFound => false,
        Err(err) => {
            return HookConfigReport {
                ok: false,
                enabled: false,
                applied: false,
                status: format!("failed to inspect {hook_rel}: {err}"),
            };
        }
    };

    if hooks_path == "hooks" && hook_exists {
        return HookConfigReport {
            ok: true,
            enabled: true,
            applied: false,
            status: "pre-commit hook already enabled (core.hooksPath = hooks)".to_string(),
        };
    }

    if !apply {
        return HookConfigReport {
            ok: true,
            enabled: false,
            applied: false,
            status: "would enable hooks/pre-commit (core.hooksPath = hooks)".to_string(),
        };
    }

    let mut applied = false;
    if !hook_exists {
        if let Some(parent) = hook_abs.parent()
            && let Err(err) = fs::create_dir_all(parent)
        {
            return HookConfigReport {
                ok: false,
                enabled: false,
                applied: false,
                status: format!("failed to create hooks directory: {err}"),
            };
        }
        let script =
            "#!/bin/sh\n# Validate PerAc workspace before commit.\nexec perac check --quiet\n";
        if let Err(err) = fs::write(&hook_abs, script) {
            return HookConfigReport {
                ok: false,
                enabled: false,
                applied: false,
                status: format!("failed to write {hook_rel}: {err}"),
            };
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&hook_abs, fs::Permissions::from_mode(0o755));
        }
        applied = true;
    }

    if hooks_path != "hooks" {
        match Command::new("git")
            .args(["config", "core.hooksPath", "hooks"])
            .current_dir(ws.root())
            .output()
        {
            Ok(out) if out.status.success() => applied = true,
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return HookConfigReport {
                    ok: false,
                    enabled: false,
                    applied: false,
                    status: format!("failed to set core.hooksPath: {err}"),
                };
            }
            Err(err) => {
                return HookConfigReport {
                    ok: false,
                    enabled: false,
                    applied: false,
                    status: format!("failed to invoke git config: {err}"),
                };
            }
        }
    }

    HookConfigReport {
        ok: true,
        enabled: true,
        applied,
        status: "pre-commit hook enabled (core.hooksPath = hooks)".to_string(),
    }
}

fn write_if_absent(
    ws: &Workspace,
    rel: &str,
    bytes: &[u8],
    created: &mut Vec<String>,
    skipped: &mut Vec<String>,
) -> Result<(), PeracError> {
    let target = ws.confine(rel)?;
    if fs::symlink_metadata(&target).is_ok() {
        skipped.push(rel.to_string());
        return Ok(());
    }
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(&target, bytes)?;
    created.push(rel.to_string());
    Ok(())
}
