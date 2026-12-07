use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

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

const EMPTY_INDEX_MD: &str = "\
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
