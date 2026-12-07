use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use perac_core::doctor::{self, DoctorOptions};
use perac_core::harness::{self, HarnessKind, McpCheckState, McpServerSpec};
use perac_core::link_state::{
    LinkStatus, backup_path, bytes_hash, classify_link, create_link, normalize_link_target,
    tree_hash,
};
use perac_core::sync::{self, SyncOptions};
use perac_core::{AssetType, Workspace, parse_frontmatter};

fn create_test_dir_link(target: &Path, link: &Path) {
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    #[cfg(windows)]
    {
        junction::create(target, link).expect("Windows junction creation must work unprivileged");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).expect("Unix dir symlink creation");
    }
}

fn setup_fixture_workspace() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("skills/colon-skill")).unwrap();
    fs::write(
        root.join("skills/colon-skill/SKILL.md"),
        "---\nname: colon-skill\ndescription: \"Use when routing: handles colons and \\\"quotes\\\" safely.\"\nevals: none\n---\n\n# Colon Skill\n\nStep one.\n",
    )
    .unwrap();

    fs::create_dir_all(root.join("skills/old-skill")).unwrap();
    fs::write(
        root.join("skills/old-skill/SKILL.md"),
        "---\nname: old-skill\ndescription: Use when testing deprecated skill exclusion.\nevals: none\n---\n\nOld.\n",
    )
    .unwrap();

    fs::create_dir_all(root.join("agents")).unwrap();
    fs::write(
        root.join("agents/reviewer.md"),
        "---\nname: reviewer\ndescription: Use when reviewing diffs for defects.\nevals: none\n---\n\nReview carefully.\n",
    )
    .unwrap();

    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | colon-skill | skills/colon-skill | Use when routing: handles colons and \"quotes\" safely. | — | active |\n\
         | skill | old-skill | skills/old-skill | Use when testing deprecated skill exclusion. | — | deprecated |\n\
         | agent | reviewer | agents/reviewer.md | Use when reviewing diffs for defects. | — | active |\n",
    )
    .unwrap();

    dir
}

fn make_harness_bases(root: &Path) -> BTreeMap<HarnessKind, PathBuf> {
    let mut map = BTreeMap::new();
    // Place Claude base under `claude/.claude` so `<parent>/.claude.json` stays inside the tempdir.
    map.insert(HarnessKind::Claude, root.join("claude/.claude"));
    map.insert(HarnessKind::Codex, root.join("codex/.codex"));
    map.insert(HarnessKind::Cursor, root.join("cursor/.cursor"));
    map.insert(HarnessKind::Gemini, root.join("gemini/.gemini"));
    map.insert(
        HarnessKind::OpenCode,
        root.join("opencode/.config/opencode"),
    );
    map.insert(
        HarnessKind::Windsurf,
        root.join("windsurf/.codeium/windsurf"),
    );
    map.insert(HarnessKind::Cline, root.join("cline/.cline"));
    map.insert(HarnessKind::Copilot, root.join("copilot/.copilot"));
    map
}

#[test]
fn dry_run_sync_never_mutates_harness_directory() {
    let ws_dir = setup_fixture_workspace();
    let ws = Workspace::open(ws_dir.path().to_path_buf()).unwrap();

    let harness_root = tempfile::tempdir().unwrap();
    let bases = make_harness_bases(harness_root.path());
    for base in bases.values() {
        fs::create_dir_all(base).unwrap();
    }

    let report = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            profile: None,
            plugin: None,
            mcp_servers: vec![McpServerSpec {
                name: "perac".to_string(),
                command: "perac".to_string(),
                args: vec!["mcp".to_string()],
                env: BTreeMap::new(),
            }],
            force: false,
            apply: false,
            ..Default::default()
        },
    )
    .expect("dry-run sync should succeed");

    assert!(!report.apply);
    assert!(!report.actions.is_empty());
    assert!(report.actions.iter().all(|a| !a.applied));
    assert!(report.skipped.iter().any(|s| s.contains("old-skill")));

    for (kind, base) in &bases {
        let entries: Vec<_> = fs::read_dir(base).unwrap().collect();
        assert!(
            entries.is_empty(),
            "dry-run mutated {} directory {:?}",
            kind,
            base
        );
    }
    let claude_json = bases[&HarnessKind::Claude]
        .parent()
        .unwrap()
        .join(".claude.json");
    assert!(
        !claude_json.exists(),
        "dry-run must not create .claude.json"
    );
}

#[test]
fn sync_and_doctor_work_across_claude_codex_cursor_and_gemini() {
    let ws_dir = setup_fixture_workspace();
    let ws = Workspace::open(ws_dir.path().to_path_buf()).unwrap();

    let harness_root = tempfile::tempdir().unwrap();
    let bases = make_harness_bases(harness_root.path());
    for base in bases.values() {
        fs::create_dir_all(base).unwrap();
    }

    // Seed an unrelated top-level setting in each MCP config to verify preservation and backups later.
    let claude_cfg =
        harness::adapter(HarnessKind::Claude).mcp_config_path(&bases[&HarnessKind::Claude]);
    fs::create_dir_all(claude_cfg.parent().unwrap()).unwrap();
    fs::write(&claude_cfg, r#"{"theme":"dark"}"#).unwrap();

    let sync_report = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            profile: None,
            plugin: None,
            mcp_servers: vec![McpServerSpec {
                name: "perac".to_string(),
                command: "perac".to_string(),
                args: vec!["mcp".to_string()],
                env: BTreeMap::new(),
            }],
            force: false,
            apply: true,
            ..Default::default()
        },
    )
    .expect("apply sync should succeed");

    assert!(sync_report.apply);
    assert!(
        sync_report.skipped.iter().any(|s| s.contains("old-skill")),
        "deprecated skill must be skipped: {:?}",
        sync_report.skipped
    );

    // Verify Claude, Codex, Gemini have linked skill and deprecated skill was NOT created.
    for kind in [HarnessKind::Claude, HarnessKind::Codex, HarnessKind::Gemini] {
        let base = &bases[&kind];
        let adapter = harness::adapter(kind);
        let status = adapter.inspect_asset(&ws, base, AssetType::Skill, "colon-skill", false);
        assert!(
            matches!(status, LinkStatus::Linked { .. }),
            "expected Linked skill for {kind}, got {status:?}"
        );
        assert!(!base.join("skills/old-skill").exists());
        assert_eq!(
            adapter.inspect_mcp(base, "perac"),
            McpCheckState::Registered
        );
    }

    // Verify Claude preserved existing JSON key and wrote backup on first registration over existing file.
    let claude_json_val: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&claude_cfg).unwrap()).unwrap();
    assert_eq!(claude_json_val["theme"], "dark");
    assert_eq!(claude_json_val["mcpServers"]["perac"]["command"], "perac");

    // Verify Codex TOML MCP config.
    let codex_cfg =
        harness::adapter(HarnessKind::Codex).mcp_config_path(&bases[&HarnessKind::Codex]);
    let codex_toml: toml::Value = toml::from_str(&fs::read_to_string(&codex_cfg).unwrap()).unwrap();
    assert_eq!(
        codex_toml["mcp_servers"]["perac"]["command"].as_str(),
        Some("perac")
    );

    // Verify Cursor `.mdc` rules and MCP config.
    let cursor_base = &bases[&HarnessKind::Cursor];
    let cursor_skill_mdc = cursor_base.join("rules/colon-skill.mdc");
    let cursor_agent_mdc = cursor_base.join("rules/agent-reviewer.mdc");
    assert!(cursor_skill_mdc.is_file());
    assert!(cursor_agent_mdc.is_file());
    assert!(!cursor_base.join("rules/old-skill.mdc").exists());
    let mdc_text = fs::read_to_string(&cursor_skill_mdc).unwrap();
    assert!(mdc_text.contains("description: \"Use when routing: handles colons"));
    assert!(mdc_text.contains("globs:\nalwaysApply: false"));
    assert!(!mdc_text.contains("evals: none"));
    let parsed_mdc_fm =
        parse_frontmatter(&mdc_text).expect("Cursor mdc must have valid frontmatter");
    assert!(parsed_mdc_fm["description"].contains(": "));

    let cursor_cfg = harness::adapter(HarnessKind::Cursor).mcp_config_path(cursor_base);
    let cursor_json_val: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&cursor_cfg).unwrap()).unwrap();
    assert_eq!(cursor_json_val["mcpServers"]["perac"]["command"], "perac");

    let gemini_cfg =
        harness::adapter(HarnessKind::Gemini).mcp_config_path(&bases[&HarnessKind::Gemini]);
    let gemini_json_val: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&gemini_cfg).unwrap()).unwrap();
    assert_eq!(gemini_json_val["mcpServers"]["perac"]["command"], "perac");

    // 4. Doctor audit -> clean across all 4 harnesses.
    let doc1 = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            expected_mcps: vec!["perac".to_string()],
            fix: false,
            apply: false,
        },
    )
    .expect("doctor audit should succeed");
    assert!(
        doc1.ok,
        "expected ok doctor report, errors: {:?}",
        doc1.errors
    );
    assert!(doc1.errors.is_empty());
    for h in &doc1.per_harness {
        assert!(h.present, "harness {} should be present", h.target);
        assert_eq!(h.drifted, 0, "harness {} drifted", h.target);
        assert_eq!(h.orphan, 0, "harness {} orphan", h.target);
        assert_eq!(h.missing, 0, "harness {} missing", h.target);
        assert_eq!(h.dangling, 0, "harness {} dangling", h.target);
    }

    // 5. Modify Cursor `.mdc` -> drifted == 1; fix dry-run leaves file untouched; fix + apply repairs with backup.
    let drifted_content =
        "---\ndescription: \"tampered\"\nglobs:\nalwaysApply: false\n---\n\nEdited locally.\n";
    fs::write(&cursor_skill_mdc, drifted_content).unwrap();

    let doc_drifted = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: vec![HarnessKind::Cursor],
            base_overrides: bases.clone(),
            expected_mcps: vec!["perac".to_string()],
            fix: false,
            apply: false,
        },
    )
    .unwrap();
    assert!(!doc_drifted.ok);
    assert_eq!(doc_drifted.per_harness[0].drifted, 1);

    let doc_fix_dry = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: vec![HarnessKind::Cursor],
            base_overrides: bases.clone(),
            expected_mcps: vec!["perac".to_string()],
            fix: true,
            apply: false,
        },
    )
    .unwrap();
    assert_eq!(doc_fix_dry.repairs.len(), 1);
    assert!(!doc_fix_dry.repairs[0].applied);
    assert_eq!(
        fs::read_to_string(&cursor_skill_mdc).unwrap(),
        drifted_content
    );

    let doc_fix_apply = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: vec![HarnessKind::Cursor],
            base_overrides: bases.clone(),
            expected_mcps: vec!["perac".to_string()],
            fix: true,
            apply: true,
        },
    )
    .unwrap();
    assert!(
        doc_fix_apply.ok,
        "errors after fix: {:?}",
        doc_fix_apply.errors
    );
    assert_eq!(doc_fix_apply.per_harness[0].drifted, 0);
    assert_eq!(doc_fix_apply.repairs.len(), 1);
    assert!(doc_fix_apply.repairs[0].applied);
    assert!(doc_fix_apply.repairs[0].backup.is_some());
    let rules_dir = cursor_base.join("rules");
    let has_mdc_backup = fs::read_dir(&rules_dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with("colon-skill.mdc.bak-")
    });
    assert!(has_mdc_backup, "expected .bak-* file in Cursor rules/");

    // 6. Dangling junction inside Claude `skills/removed-skill` pointing into `ws.root()`
    //    AND an unrelated third-party folder `skills/third-party` -> orphan == 1.
    let removed_target = ws.root().join("skills/removed-skill");
    fs::create_dir_all(&removed_target).unwrap();
    let claude_removed_link = bases[&HarnessKind::Claude].join("skills/removed-skill");
    create_test_dir_link(&removed_target, &claude_removed_link);
    fs::remove_dir(&removed_target).unwrap();

    let third_party = bases[&HarnessKind::Claude].join("skills/third-party");
    fs::create_dir_all(&third_party).unwrap();
    fs::write(third_party.join("SKILL.md"), "# Third party").unwrap();

    let doc_orphan = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: vec![HarnessKind::Claude],
            base_overrides: bases.clone(),
            expected_mcps: vec!["perac".to_string()],
            fix: false,
            apply: false,
        },
    )
    .unwrap();
    assert_eq!(
        doc_orphan.per_harness[0].orphan, 1,
        "expected exactly 1 orphan (ignoring third-party), health: {:?}",
        doc_orphan.per_harness[0]
    );

    // 7. Re-register MCP when config already exists -> `.bak-*` backup created alongside updated config.
    let updated_spec = McpServerSpec {
        name: "perac".to_string(),
        command: "perac".to_string(),
        args: vec![
            "--workspace".to_string(),
            "demo".to_string(),
            "mcp".to_string(),
        ],
        env: BTreeMap::new(),
    };
    for kind in HarnessKind::ALL {
        let adapter = harness::adapter(kind);
        let base = &bases[&kind];
        let cfg_path = adapter.mcp_config_path(base);
        let reg = adapter.register_mcp(base, &updated_spec, true).unwrap();
        assert!(reg.applied);
        assert!(
            reg.backup.is_some(),
            "expected backup when updating existing MCP config for {kind}"
        );
        let parent = cfg_path.parent().unwrap();
        let file_name = cfg_path.file_name().unwrap().to_string_lossy();
        let prefix = format!("{file_name}.bak-");
        let bak_count = fs::read_dir(parent)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
            .count();
        assert!(
            bak_count >= 1,
            "expected .bak-* file alongside {} for {kind}",
            cfg_path.display()
        );
    }
}

#[test]
fn windows_path_normalization_strips_verbatim_prefix_and_trailing_sep() {
    let norm_verbatim = normalize_link_target(Path::new(r"\\?\C:\repo\skills\a\"));
    let norm_plain = normalize_link_target(Path::new(r"C:\repo\skills\a"));
    assert_eq!(norm_verbatim, norm_plain);

    let norm_dots = normalize_link_target(Path::new(r"\\?\C:\repo\skills\x\..\a\.\"));
    assert_eq!(norm_dots, norm_plain);

    let ws_dir = setup_fixture_workspace();
    let ws = Workspace::open(ws_dir.path().to_path_buf()).unwrap();
    let dest_dir = tempfile::tempdir().unwrap();

    let skill_repo = ws.root().join("skills/colon-skill");
    let skill_link = dest_dir.path().join("skills/colon-skill");
    assert_eq!(
        classify_link(&ws, &skill_link, &skill_repo),
        LinkStatus::Missing
    );

    create_link(&skill_repo, &skill_link, true).expect("dir link should succeed");
    assert!(matches!(
        classify_link(&ws, &skill_link, &skill_repo),
        LinkStatus::Linked { .. }
    ));

    // Foreign link detection
    let outside = tempfile::tempdir().unwrap();
    let foreign_link = dest_dir.path().join("skills/foreign-skill");
    create_link(outside.path(), &foreign_link, true).unwrap();
    assert!(matches!(
        classify_link(&ws, &foreign_link, &skill_repo),
        LinkStatus::Foreign { .. }
    ));

    // Tree hash + copy drift detection
    let copy_dir = dest_dir.path().join("skills/copy-skill");
    fs::create_dir_all(&copy_dir).unwrap();
    fs::copy(skill_repo.join("SKILL.md"), copy_dir.join("SKILL.md")).unwrap();
    assert_eq!(
        tree_hash(&copy_dir).unwrap(),
        tree_hash(&skill_repo).unwrap()
    );
    assert_eq!(
        classify_link(&ws, &copy_dir, &skill_repo),
        LinkStatus::Copy { drifted: false }
    );
    fs::write(copy_dir.join("SKILL.md"), "modified").unwrap();
    assert_eq!(
        classify_link(&ws, &copy_dir, &skill_repo),
        LinkStatus::Copy { drifted: true }
    );
    assert_ne!(bytes_hash(b"a"), bytes_hash(b"b"));

    // Backup collision suffix
    let sample_file = dest_dir.path().join("settings.json");
    fs::write(&sample_file, "{}").unwrap();
    let bak1 = backup_path(&sample_file);
    assert!(
        bak1.file_name()
            .unwrap()
            .to_string_lossy()
            .contains(".bak-")
    );
    fs::write(&bak1, "{}").unwrap();
    let bak2 = backup_path(&sample_file);
    assert_ne!(bak1, bak2);

    // File symlink check: succeeds when privileged or returns actionable Developer Mode error on Windows 1314
    let agent_repo = ws.root().join("agents/reviewer.md");
    let agent_link = dest_dir.path().join("agents/reviewer.md");
    match create_link(&agent_repo, &agent_link, false) {
        Ok(()) => {
            assert!(matches!(
                classify_link(&ws, &agent_link, &agent_repo),
                LinkStatus::Linked { .. }
            ));
        }
        Err(err) => {
            let msg = err.to_string();
            assert!(
                msg.contains("Developer Mode") || msg.contains("1314"),
                "expected actionable Developer Mode error on Windows file symlink failure, got: {msg}"
            );
        }
    }

    // Cursor frontmatter stripping and HarnessKind roundtrip
    let mdc = harness::render_cursor_mdc("Use when A: B", "---\nname: x\n---\n\n# Body\n");
    assert!(mdc.starts_with(
        "---\ndescription: \"Use when A: B\"\nglobs:\nalwaysApply: false\n---\n\n# Body\n"
    ));
    assert_eq!(
        "cursor".parse::<HarnessKind>().unwrap(),
        HarnessKind::Cursor
    );
    assert!("bogus".parse::<HarnessKind>().is_err());

    // UNC normalization where share name matches server or substring
    let norm_unc = normalize_link_target(Path::new(r"\\?\UNC\share\share\folder\sub\..\"));
    assert_eq!(norm_unc, PathBuf::from(r"\\share\share\folder"));
}

#[test]
fn doctor_repairs_dangling_and_copy_assets_warns_on_deprecated_and_checks_hooks() {
    let ws_dir = setup_fixture_workspace();
    let root = ws_dir.path();
    fs::create_dir_all(root.join("hooks")).unwrap();
    fs::write(root.join("hooks/pre-commit"), "#!/bin/sh\nexit 0\n").unwrap();
    let git_ok = Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .status()
        .is_ok_and(|s| s.success());

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let harness_root = tempfile::tempdir().unwrap();
    let bases = make_harness_bases(harness_root.path());

    // 1. Dangling skill link in Claude + identical copy in Codex + still-linked deprecated skill in Gemini.
    let missing_target = root.join("skills/temp-gone");
    fs::create_dir_all(&missing_target).unwrap();
    let claude_dangling = bases[&HarnessKind::Claude].join("skills/colon-skill");
    create_test_dir_link(&missing_target, &claude_dangling);
    fs::remove_dir(&missing_target).unwrap();

    let codex_copy = bases[&HarnessKind::Codex].join("skills/colon-skill");
    fs::create_dir_all(&codex_copy).unwrap();
    fs::copy(
        root.join("skills/colon-skill/SKILL.md"),
        codex_copy.join("SKILL.md"),
    )
    .unwrap();

    create_test_dir_link(
        &root.join("skills/old-skill"),
        &bases[&HarnessKind::Gemini].join("skills/old-skill"),
    );

    // Invalid JSON in Cursor MCP config should surface an error in doctor.
    fs::create_dir_all(&bases[&HarnessKind::Cursor]).unwrap();
    fs::write(bases[&HarnessKind::Cursor].join("mcp.json"), "{invalid").unwrap();

    let before = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            expected_mcps: vec!["perac".to_string()],
            fix: true,
            apply: false,
        },
    )
    .unwrap();
    assert!(!before.ok);
    assert_eq!(before.per_harness[0].dangling, 1); // Claude
    assert_eq!(before.per_harness[1].copy, 1); // Codex
    assert_eq!(before.repairs.len(), 2);
    assert!(before.repairs.iter().all(|r| !r.applied));
    assert!(
        before
            .warnings
            .iter()
            .any(|w| w.contains("old-skill") && w.contains("deprecated")),
        "expected deprecated still-linked warning: {:?}",
        before.warnings
    );
    if git_ok {
        assert!(!before.hook_enabled);
        assert!(
            before
                .warnings
                .iter()
                .any(|w| w.contains("pre-commit hook not enabled")),
            "expected git hook warning: {:?}",
            before.warnings
        );
    }

    // Apply fixes for Claude (dangling) and Codex (identical copy -> backup + junction).
    let after = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: vec![HarnessKind::Claude, HarnessKind::Codex],
            base_overrides: bases.clone(),
            expected_mcps: vec![],
            fix: true,
            apply: true,
        },
    )
    .unwrap();
    assert!(after.ok, "expected ok after repair: {:?}", after.errors);
    assert_eq!(after.per_harness[0].dangling, 0);
    assert_eq!(after.per_harness[1].copy, 0);
    assert_eq!(after.repairs.len(), 2);
    assert!(after.repairs.iter().all(|r| r.applied));
    assert!(
        after
            .repairs
            .iter()
            .any(|r| r.harness == HarnessKind::Codex && r.backup.is_some())
    );

    if git_ok {
        let cfg = Command::new("git")
            .args(["config", "core.hooksPath", "hooks"])
            .current_dir(root)
            .status()
            .unwrap();
        assert!(cfg.success());
        let with_hook = doctor::audit(
            &ws,
            &DoctorOptions {
                targets: vec![HarnessKind::Claude],
                base_overrides: bases.clone(),
                expected_mcps: vec![],
                fix: false,
                apply: false,
            },
        )
        .unwrap();
        assert!(with_hook.hook_enabled);
    }
}

#[test]
fn sync_honors_profiles_harness_filtering_cursor_collision_and_portable_json() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("skills/audit")).unwrap();
    fs::write(
        root.join("skills/audit/SKILL.md"),
        "---\nname: audit\ndescription: Use when auditing skill.\n---\n\nSkill body.\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("skills/claude-only")).unwrap();
    fs::write(
        root.join("skills/claude-only/SKILL.md"),
        "---\nname: claude-only\ndescription: Use when only targeting claude.\n---\n\nClaude body.\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("agents")).unwrap();
    fs::write(
        root.join("agents/audit.md"),
        "---\nname: audit\ndescription: Use when auditing via agent.\n---\n\nAgent body.\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("profiles")).unwrap();
    fs::write(
        root.join("profiles/focused.json"),
        r#"{"description":"Focused","skills":["audit","claude-only"],"agents":["audit"],"mcp":[]}"#,
    )
    .unwrap();
    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | audit | skills/audit | Use when auditing skill. | — | active |\n\
         | skill | claude-only | skills/claude-only | Use when only targeting claude. | claude | active |\n\
         | agent | audit | agents/audit.md | Use when auditing via agent. | cursor, claude | active |\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let harness_root = tempfile::tempdir().unwrap();
    let bases = make_harness_bases(harness_root.path());

    let report = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: vec![HarnessKind::Claude, HarnessKind::Cursor, HarnessKind::Codex],
            base_overrides: bases.clone(),
            profile: Some("focused".to_string()),
            plugin: None,
            mcp_servers: vec![],
            force: false,
            apply: true,
            ..Default::default()
        },
    )
    .unwrap();

    assert!(
        bases[&HarnessKind::Claude]
            .join("skills/claude-only")
            .exists()
    );
    assert!(
        !bases[&HarnessKind::Codex]
            .join("skills/claude-only")
            .exists()
    );
    assert!(
        !bases[&HarnessKind::Cursor]
            .join("rules/claude-only.mdc")
            .exists()
    );

    // Cursor disambiguates colliding skill and agent names (`audit.mdc` vs `agent-audit.mdc`)
    assert!(
        bases[&HarnessKind::Cursor]
            .join("rules/audit.mdc")
            .is_file()
    );
    assert!(
        bases[&HarnessKind::Cursor]
            .join("rules/agent-audit.mdc")
            .is_file()
    );

    // Doctor reports expected counts accurately per harness (Codex only expects `skills/audit`)
    let doc = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: vec![HarnessKind::Claude, HarnessKind::Cursor, HarnessKind::Codex],
            base_overrides: bases.clone(),
            expected_mcps: vec![],
            fix: false,
            apply: false,
        },
    )
    .unwrap();
    assert!(doc.ok);
    assert_eq!(doc.per_harness[0].expected, 3); // Claude
    assert_eq!(doc.per_harness[1].expected, 2); // Cursor
    assert_eq!(doc.per_harness[2].expected, 1); // Codex

    // Portable snapshots must never leak host base paths
    let doc_json = serde_json::to_string(&doc.per_harness).unwrap();
    let sync_json = serde_json::to_string(&report).unwrap();
    let harness_root_str = harness_root.path().to_string_lossy();
    assert!(!doc_json.contains(harness_root_str.as_ref()));
    assert!(!sync_json.contains(harness_root_str.as_ref()));
}

#[test]
fn doctor_repairs_dangling_cursor_mdc_links_by_regenerating_files() {
    let ws_dir = setup_fixture_workspace();
    let ws = Workspace::open(ws_dir.path().to_path_buf()).unwrap();

    let harness_root = tempfile::tempdir().unwrap();
    let bases = make_harness_bases(harness_root.path());
    let cursor_base = &bases[&HarnessKind::Cursor];

    // Create dangling junctions at both Cursor skill and agent `.mdc` destinations.
    let gone_skill = harness_root.path().join("gone-skill");
    let gone_agent = harness_root.path().join("gone-agent");
    fs::create_dir_all(&gone_skill).unwrap();
    fs::create_dir_all(&gone_agent).unwrap();

    let skill_mdc = cursor_base.join("rules/colon-skill.mdc");
    let agent_mdc = cursor_base.join("rules/agent-reviewer.mdc");
    create_test_dir_link(&gone_skill, &skill_mdc);
    create_test_dir_link(&gone_agent, &agent_mdc);
    fs::remove_dir(&gone_skill).unwrap();
    fs::remove_dir(&gone_agent).unwrap();

    let dry = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: vec![HarnessKind::Cursor],
            base_overrides: bases.clone(),
            expected_mcps: vec![],
            fix: true,
            apply: false,
        },
    )
    .unwrap();
    assert!(!dry.ok);
    assert_eq!(dry.per_harness[0].dangling, 2);
    assert_eq!(dry.repairs.len(), 2);
    assert!(
        dry.repairs
            .iter()
            .all(|r| r.action == "would regenerate" && !r.applied)
    );

    let fixed = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: vec![HarnessKind::Cursor],
            base_overrides: bases.clone(),
            expected_mcps: vec![],
            fix: true,
            apply: true,
        },
    )
    .unwrap();
    assert!(
        fixed.ok,
        "expected ok after Cursor dangling repair: {:?}",
        fixed.errors
    );
    assert_eq!(fixed.per_harness[0].dangling, 0);
    assert_eq!(fixed.per_harness[0].linked, 2);
    assert_eq!(fixed.repairs.len(), 2);
    assert!(
        fixed
            .repairs
            .iter()
            .all(|r| r.action == "regenerated" && r.applied)
    );

    assert!(skill_mdc.is_file());
    assert!(agent_mdc.is_file());
    let skill_text = fs::read_to_string(&skill_mdc).unwrap();
    assert!(parse_frontmatter(&skill_text).is_some());
    assert!(skill_text.contains("alwaysApply: false"));
}

#[test]
fn dry_run_sync_with_force_plans_relink_for_mismatched_intra_workspace_link() {
    let ws_dir = setup_fixture_workspace();
    let root = ws_dir.path();

    fs::create_dir_all(root.join("skills/other-skill")).unwrap();
    fs::write(
        root.join("skills/other-skill/SKILL.md"),
        "---\nname: other-skill\ndescription: Use when testing other skill.\nevals: none\n---\n\nOther.\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let harness_root = tempfile::tempdir().unwrap();
    let bases = make_harness_bases(harness_root.path());
    let claude_base = &bases[&HarnessKind::Claude];

    // Point Claude's `skills/colon-skill` at a different intra-workspace skill (`skills/other-skill`).
    let wrong_target = root.join("skills/other-skill");
    let claude_dest = claude_base.join("skills/colon-skill");
    create_test_dir_link(&wrong_target, &claude_dest);

    let without_force = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: vec![HarnessKind::Claude],
            base_overrides: bases.clone(),
            profile: None,
            plugin: None,
            mcp_servers: vec![],
            force: false,
            apply: false,
            ..Default::default()
        },
    )
    .unwrap();
    let colon_no_force = without_force
        .actions
        .iter()
        .find(|a| a.asset == "skills/colon-skill")
        .expect("colon-skill action");
    assert_eq!(colon_no_force.action, "skip (linked)");
    assert!(!colon_no_force.applied);

    let with_force_dry = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: vec![HarnessKind::Claude],
            base_overrides: bases.clone(),
            profile: None,
            plugin: None,
            mcp_servers: vec![],
            force: true,
            apply: false,
            ..Default::default()
        },
    )
    .unwrap();
    let colon_force_dry = with_force_dry
        .actions
        .iter()
        .find(|a| a.asset == "skills/colon-skill")
        .expect("colon-skill action");
    assert_eq!(colon_force_dry.action, "would re-link");
    assert!(!colon_force_dry.applied);

    // Confirm dry-run did not modify the link target.
    assert_eq!(
        classify_link(&ws, &claude_dest, &root.join("skills/colon-skill")),
        LinkStatus::Linked {
            target: "skills/other-skill".to_string()
        }
    );

    let with_force_apply = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: vec![HarnessKind::Claude],
            base_overrides: bases.clone(),
            profile: None,
            plugin: None,
            mcp_servers: vec![],
            force: true,
            apply: true,
            ..Default::default()
        },
    )
    .unwrap();
    let colon_force_apply = with_force_apply
        .actions
        .iter()
        .find(|a| a.asset == "skills/colon-skill")
        .expect("colon-skill action");
    assert_eq!(colon_force_apply.action, "re-linked");
    assert!(colon_force_apply.applied);
    assert_eq!(
        classify_link(&ws, &claude_dest, &root.join("skills/colon-skill")),
        LinkStatus::Linked {
            target: "skills/colon-skill".to_string()
        }
    );
}

#[cfg(windows)]
#[test]
fn dangling_intra_workspace_link_with_case_mismatch_reports_relative_target() {
    let ws_dir = setup_fixture_workspace();
    let root = ws_dir.path();
    let toggled_root: String = root
        .to_string_lossy()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() {
                c.to_ascii_uppercase()
            } else if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else {
                c
            }
        })
        .collect();
    let ws = Workspace::open(PathBuf::from(&toggled_root)).unwrap();

    let harness_root = tempfile::tempdir().unwrap();
    let missing_target = root.join("skills/case-gone");
    fs::create_dir_all(&missing_target).unwrap();
    let link_dest = harness_root.path().join("claude/.claude/skills/case-gone");
    create_test_dir_link(&missing_target, &link_dest);
    fs::remove_dir(&missing_target).unwrap();

    let status = classify_link(&ws, &link_dest, &ws.root().join("skills/case-gone"));
    assert_eq!(
        status,
        LinkStatus::Dangling {
            target: "skills/case-gone".to_string()
        }
    );
}
