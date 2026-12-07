use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use perac_core::doctor::{self, DoctorOptions};
use perac_core::guide::{self, GuideOptions};
use perac_core::harness::{self, HarnessKind, HarnessScope, McpCheckState, McpServerSpec};
use perac_core::link_state::LinkStatus;
use perac_core::starter;
use perac_core::sync::{self, SyncOptions};
use perac_core::usage::{self, UsageOptions, UsageSource};
use perac_core::{AssetType, Workspace, parse_frontmatter};

fn make_eight_harness_bases(root: &Path) -> BTreeMap<HarnessKind, PathBuf> {
    let mut map = BTreeMap::new();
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

fn is_link_or_reparse(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

fn setup_eight_harness_workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let ws = starter::init_workspace(dir.path(), true).unwrap();
    let root = dir.path();

    // Add a cross-harness agent (`—`) so all 4 new adapters sync both skills and agents.
    fs::write(
        root.join("agents/cross-helper.md"),
        "---\nname: cross-helper\ndescription: Use when assisting across all eight harnesses.\nevals: none\n---\n\n# Cross Helper\n\nFollow project rules.\n",
    )
    .unwrap();

    // Add active, deprecated, and harness-scoped mcp.json servers.
    fs::create_dir_all(root.join("mcp/sqlite")).unwrap();
    fs::write(
        root.join("mcp/sqlite/mcp.json"),
        r#"{
  "description": "SQLite read-only query server",
  "command": "uvx",
  "args": ["mcp-server-sqlite@0.6.2", "--db-path", "./app.db"],
  "env": {
    "SQLITE_MODE": "ro"
  }
}
"#,
    )
    .unwrap();

    fs::create_dir_all(root.join("mcp/ignored-deprecated")).unwrap();
    fs::write(
        root.join("mcp/ignored-deprecated/mcp.json"),
        r#"{ "command": "uvx", "args": ["old-server@1.0.0"] }"#,
    )
    .unwrap();

    fs::create_dir_all(root.join("mcp/claude-only")).unwrap();
    fs::write(
        root.join("mcp/claude-only/mcp.json"),
        r#"{ "command": "uvx", "args": ["claude-only@1.0.0"] }"#,
    )
    .unwrap();

    let mut index = fs::read_to_string(root.join("INDEX.md")).unwrap();
    index.push_str(
        "| agent | cross-helper | agents/cross-helper.md | Use when assisting across all eight harnesses. | — | active |\n\
         | mcp | sqlite | mcp/sqlite | SQLite read-only query server | — | active |\n\
         | mcp | ignored-deprecated | mcp/ignored-deprecated | Deprecated server | — | deprecated |\n\
         | mcp | claude-only | mcp/claude-only | Claude only server | claude | active |\n",
    );
    fs::write(root.join("INDEX.md"), index).unwrap();

    (dir, ws)
}

#[test]
fn eight_harnesses_sync_mcp_and_doctor_verify_all_four_new_adapters() {
    assert_eq!(HarnessKind::ALL.len(), 8);

    let (_ws_dir, ws) = setup_eight_harness_workspace();
    let harness_root = tempfile::tempdir().unwrap();
    let bases = make_eight_harness_bases(harness_root.path());
    let new_four = [
        HarnessKind::OpenCode,
        HarnessKind::Windsurf,
        HarnessKind::Cline,
        HarnessKind::Copilot,
    ];
    for kind in new_four {
        fs::create_dir_all(&bases[&kind]).unwrap();
    }

    let perac_spec = McpServerSpec {
        name: "perac".to_string(),
        command: "perac".to_string(),
        args: vec!["mcp".to_string()],
        env: BTreeMap::new(),
    };

    // 1. Dry-run never mutates the 4 new harness directories or MCP configs.
    let dry = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: new_four.to_vec(),
            base_overrides: bases.clone(),
            profile: None,
            plugin: None,
            mcp_servers: vec![perac_spec.clone()],
            scope: HarnessScope::Global,
            copy_only: false,
            force: false,
            apply: false,
        },
    )
    .expect("dry-run sync should succeed");
    assert!(!dry.apply);
    assert!(dry.actions.iter().all(|a| !a.applied));
    for kind in new_four {
        assert!(
            fs::read_dir(&bases[&kind]).unwrap().next().is_none(),
            "dry-run mutated {kind} root"
        );
    }

    // 2. Apply sync across OpenCode, Windsurf, Cline, Copilot.
    let applied = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: new_four.to_vec(),
            base_overrides: bases.clone(),
            profile: None,
            plugin: None,
            mcp_servers: vec![perac_spec.clone()],
            scope: HarnessScope::Global,
            copy_only: false,
            force: false,
            apply: true,
        },
    )
    .expect("apply sync across new four adapters should succeed");
    assert!(applied.apply);

    // OpenCode: linked skills/agents + opencode.json `mcp` (`type: "local"`, `command` array, `environment`)
    let oc_base = &bases[&HarnessKind::OpenCode];
    let oc_adapter = harness::adapter(HarnessKind::OpenCode);
    assert!(matches!(
        oc_adapter.inspect_asset(&ws, oc_base, AssetType::Skill, "librarian", false),
        LinkStatus::Linked { .. }
    ));
    let oc_agent_status =
        oc_adapter.inspect_asset(&ws, oc_base, AssetType::Agent, "cross-helper", false);
    assert!(matches!(
        oc_agent_status,
        LinkStatus::Linked { .. } | LinkStatus::Copy { drifted: false }
    ));
    let oc_cfg_path = oc_adapter.mcp_config_path(oc_base);
    assert_eq!(oc_cfg_path, oc_base.join("opencode.json"));
    let oc_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&oc_cfg_path).unwrap()).unwrap();
    assert_eq!(oc_json["mcp"]["perac"]["type"], "local");
    assert_eq!(
        oc_json["mcp"]["perac"]["command"],
        serde_json::json!(["perac", "mcp"])
    );
    assert!(oc_json["mcp"]["perac"].get("environment").is_none());
    assert_eq!(oc_json["mcp"]["sqlite"]["type"], "local");
    assert_eq!(
        oc_json["mcp"]["sqlite"]["command"],
        serde_json::json!(["uvx", "mcp-server-sqlite@0.6.2", "--db-path", "./app.db"])
    );
    assert_eq!(oc_json["mcp"]["sqlite"]["environment"]["SQLITE_MODE"], "ro");
    assert!(oc_json["mcp"].get("ignored-deprecated").is_none());
    assert!(oc_json["mcp"].get("claude-only").is_none());

    // Windsurf: rules/<name>.md + rules/agent-<name>.md + mcp_config.json `mcpServers`
    let ws_base = &bases[&HarnessKind::Windsurf];
    let ws_skill_rule = ws_base.join("rules/librarian.md");
    let ws_agent_rule = ws_base.join("rules/agent-cross-helper.md");
    assert!(ws_skill_rule.is_file());
    assert!(ws_agent_rule.is_file());
    let ws_rule_text = fs::read_to_string(&ws_skill_rule).unwrap();
    assert!(parse_frontmatter(&ws_rule_text).is_some());
    assert!(!ws_rule_text.contains("evals: none"));
    let ws_cfg_path = harness::adapter(HarnessKind::Windsurf).mcp_config_path(ws_base);
    assert_eq!(ws_cfg_path, ws_base.join("mcp_config.json"));
    let ws_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&ws_cfg_path).unwrap()).unwrap();
    assert_eq!(ws_json["mcpServers"]["perac"]["command"], "perac");
    assert_eq!(ws_json["mcpServers"]["sqlite"]["command"], "uvx");
    assert_eq!(ws_json["mcpServers"]["sqlite"]["env"]["SQLITE_MODE"], "ro");
    assert!(ws_json["mcpServers"].get("ignored-deprecated").is_none());
    assert!(ws_json["mcpServers"].get("claude-only").is_none());

    // Cline: rules/<name>.md + rules/agent-<name>.md + data/settings/cline_mcp_settings.json `mcpServers`
    let cl_base = &bases[&HarnessKind::Cline];
    let cl_skill_rule = cl_base.join("rules/librarian.md");
    let cl_agent_rule = cl_base.join("rules/agent-cross-helper.md");
    assert!(cl_skill_rule.is_file());
    assert!(cl_agent_rule.is_file());
    assert!(parse_frontmatter(&fs::read_to_string(&cl_skill_rule).unwrap()).is_some());
    let cl_cfg_path = harness::adapter(HarnessKind::Cline).mcp_config_path(cl_base);
    assert_eq!(
        cl_cfg_path,
        cl_base.join("data/settings/cline_mcp_settings.json")
    );
    let cl_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&cl_cfg_path).unwrap()).unwrap();
    assert_eq!(cl_json["mcpServers"]["perac"]["command"], "perac");
    assert_eq!(cl_json["mcpServers"]["sqlite"]["env"]["SQLITE_MODE"], "ro");

    // Copilot: instructions/<name>.instructions.md + agents/<name>.agent.md + mcp-config.json `servers`
    let cp_base = &bases[&HarnessKind::Copilot];
    let cp_skill_inst = cp_base.join("instructions/librarian.instructions.md");
    let cp_agent_file = cp_base.join("agents/cross-helper.agent.md");
    assert!(cp_skill_inst.is_file());
    assert!(cp_agent_file.is_file());
    assert!(parse_frontmatter(&fs::read_to_string(&cp_skill_inst).unwrap()).is_some());
    assert!(parse_frontmatter(&fs::read_to_string(&cp_agent_file).unwrap()).is_some());
    let cp_cfg_path = harness::adapter(HarnessKind::Copilot).mcp_config_path(cp_base);
    assert_eq!(cp_cfg_path, cp_base.join("mcp-config.json"));
    let cp_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&cp_cfg_path).unwrap()).unwrap();
    assert_eq!(cp_json["servers"]["perac"]["type"], "stdio");
    assert_eq!(cp_json["servers"]["perac"]["command"], "perac");
    assert_eq!(cp_json["servers"]["sqlite"]["type"], "stdio");
    assert_eq!(cp_json["servers"]["sqlite"]["env"]["SQLITE_MODE"], "ro");
    assert!(cp_json["servers"].get("ignored-deprecated").is_none());

    // 3. Doctor reports clean across all 4 new targets.
    let doc_clean = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: new_four.to_vec(),
            base_overrides: bases.clone(),
            expected_mcps: vec!["perac".to_string(), "sqlite".to_string()],
            fix: false,
            apply: false,
        },
    )
    .expect("doctor audit should succeed");
    assert!(doc_clean.ok, "doctor errors: {:?}", doc_clean.errors);
    for h in &doc_clean.per_harness {
        assert!(h.present);
        assert_eq!(h.missing, 0, "{} missing", h.target);
        assert_eq!(h.drifted, 0, "{} drifted", h.target);
        assert_eq!(h.orphan, 0, "{} orphan", h.target);
        assert_eq!(h.dangling, 0, "{} dangling", h.target);
    }

    // 4. Tamper Windsurf, Cline, and Copilot generated rules -> doctor detects drift and `--fix --apply` repairs with backup.
    fs::write(&ws_skill_rule, "tampered windsurf").unwrap();
    fs::write(&cl_skill_rule, "tampered cline").unwrap();
    fs::write(&cp_skill_inst, "tampered copilot inst").unwrap();
    fs::write(&cp_agent_file, "tampered copilot agent").unwrap();

    let doc_drifted = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: vec![
                HarnessKind::Windsurf,
                HarnessKind::Cline,
                HarnessKind::Copilot,
            ],
            base_overrides: bases.clone(),
            expected_mcps: vec![],
            fix: true,
            apply: false,
        },
    )
    .unwrap();
    assert!(!doc_drifted.ok);
    assert_eq!(doc_drifted.repairs.len(), 4);
    assert!(doc_drifted.repairs.iter().all(|r| !r.applied));
    assert_eq!(
        fs::read_to_string(&ws_skill_rule).unwrap(),
        "tampered windsurf"
    );

    let doc_fixed = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: vec![
                HarnessKind::Windsurf,
                HarnessKind::Cline,
                HarnessKind::Copilot,
            ],
            base_overrides: bases.clone(),
            expected_mcps: vec![],
            fix: true,
            apply: true,
        },
    )
    .unwrap();
    assert!(doc_fixed.ok, "errors after repair: {:?}", doc_fixed.errors);
    assert_eq!(doc_fixed.repairs.len(), 4);
    assert!(
        doc_fixed
            .repairs
            .iter()
            .all(|r| r.applied && r.action == "regenerated" && r.backup.is_some())
    );

    // 5. `opts.mcp_servers` overrides workspace `mcp/sqlite/mcp.json` when same server name is given.
    let override_sqlite = McpServerSpec {
        name: "sqlite".to_string(),
        command: "custom-sqlite".to_string(),
        args: vec!["--custom".to_string()],
        env: BTreeMap::new(),
    };
    sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: vec![HarnessKind::OpenCode],
            base_overrides: bases.clone(),
            mcp_servers: vec![override_sqlite],
            apply: true,
            ..Default::default()
        },
    )
    .unwrap();
    let oc_override_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&oc_cfg_path).unwrap()).unwrap();
    assert_eq!(
        oc_override_json["mcp"]["sqlite"]["command"],
        serde_json::json!(["custom-sqlite", "--custom"])
    );

    // 6. Verify HarnessScope::Project paths + copy_only: true materializes non-symlink self-contained copies.
    let proj_dir = tempfile::tempdir().unwrap();
    let proj_root = proj_dir.path();
    let mut proj_bases = BTreeMap::new();
    for kind in HarnessKind::ALL {
        let pbase = harness::adapter(kind).default_project_root(proj_root);
        proj_bases.insert(kind, pbase);
    }
    assert_eq!(proj_bases[&HarnessKind::Claude], proj_root.join(".claude"));
    assert_eq!(
        proj_bases[&HarnessKind::OpenCode],
        proj_root.join(".opencode")
    );
    assert_eq!(
        proj_bases[&HarnessKind::Windsurf],
        proj_root.join(".windsurf")
    );
    assert_eq!(
        proj_bases[&HarnessKind::Cline],
        proj_root.join(".clinerules")
    );
    assert_eq!(proj_bases[&HarnessKind::Copilot], proj_root.join(".github"));

    assert_eq!(
        harness::adapter(HarnessKind::Claude)
            .mcp_config_path_for_scope(&proj_bases[&HarnessKind::Claude], HarnessScope::Project),
        proj_root.join(".mcp.json")
    );
    assert_eq!(
        harness::adapter(HarnessKind::OpenCode)
            .mcp_config_path_for_scope(&proj_bases[&HarnessKind::OpenCode], HarnessScope::Project),
        proj_root.join("opencode.json")
    );
    assert_eq!(
        harness::adapter(HarnessKind::Cline)
            .mcp_config_path_for_scope(&proj_bases[&HarnessKind::Cline], HarnessScope::Project),
        proj_root.join(".cline/mcp_settings.json")
    );
    assert_eq!(
        harness::adapter(HarnessKind::Copilot)
            .mcp_config_path_for_scope(&proj_bases[&HarnessKind::Copilot], HarnessScope::Project),
        proj_root.join(".github/mcp-config.json")
    );

    sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: proj_bases.clone(),
            mcp_servers: vec![perac_spec],
            scope: HarnessScope::Project,
            copy_only: true,
            force: false,
            apply: true,
            ..Default::default()
        },
    )
    .expect("project copy_only sync should succeed");

    for kind in [
        HarnessKind::Claude,
        HarnessKind::Codex,
        HarnessKind::Gemini,
        HarnessKind::OpenCode,
    ] {
        let skill_dest = proj_bases[&kind].join("skills/librarian");
        let agent_dest = proj_bases[&kind].join("agents/cross-helper.md");
        assert!(skill_dest.join("SKILL.md").is_file());
        assert!(agent_dest.is_file());
        assert!(
            !is_link_or_reparse(&skill_dest),
            "{kind} copy_only skill must not be symlink/junction"
        );
        assert!(
            !is_link_or_reparse(&agent_dest),
            "{kind} copy_only agent must not be symlink"
        );
        assert_eq!(
            harness::adapter(kind).inspect_mcp_in_scope(
                &proj_bases[&kind],
                HarnessScope::Project,
                "perac"
            ),
            McpCheckState::Registered
        );
        assert_eq!(
            harness::adapter(kind).inspect_mcp_in_scope(
                &proj_bases[&kind],
                HarnessScope::Project,
                "sqlite"
            ),
            McpCheckState::Registered
        );
    }
    assert!(proj_root.join(".mcp.json").is_file());
    assert!(proj_root.join("opencode.json").is_file());
    assert!(proj_root.join(".cline/mcp_settings.json").is_file());
    assert!(proj_root.join(".github/mcp-config.json").is_file());

    // Re-running copy_only sync is a clean no-op, and drifted copy with `--force --apply` creates `.bak-*`.
    let second_copy = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: vec![HarnessKind::OpenCode],
            base_overrides: proj_bases.clone(),
            scope: HarnessScope::Project,
            copy_only: true,
            force: false,
            apply: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        second_copy
            .actions
            .iter()
            .filter(|a| a.asset == "skills/librarian" || a.asset == "agents/cross-helper.md")
            .all(|a| !a.applied)
    );

    let oc_proj_agent = proj_bases[&HarnessKind::OpenCode].join("agents/cross-helper.md");
    fs::write(&oc_proj_agent, "edited locally").unwrap();
    let forced_copy = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: vec![HarnessKind::OpenCode],
            base_overrides: proj_bases.clone(),
            scope: HarnessScope::Project,
            copy_only: true,
            force: true,
            apply: true,
            ..Default::default()
        },
    )
    .unwrap();
    let agent_action = forced_copy
        .actions
        .iter()
        .find(|a| a.asset == "agents/cross-helper.md")
        .unwrap();
    assert!(agent_action.applied);
    assert!(agent_action.backup.is_some());
}

#[test]
fn sync_and_doctor_default_targets_ignore_uninstalled_harnesses() {
    let (_ws_dir, ws) = setup_eight_harness_workspace();
    let harness_root = tempfile::tempdir().unwrap();
    let bases = make_eight_harness_bases(harness_root.path());

    // Only Claude directory exists; all other 7 harnesses are uninstalled.
    fs::create_dir_all(&bases[&HarnessKind::Claude]).unwrap();

    let perac_spec = McpServerSpec {
        name: "perac".to_string(),
        command: "perac".to_string(),
        args: vec!["mcp".to_string()],
        env: BTreeMap::new(),
    };

    let sync_report = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: Vec::new(),
            base_overrides: bases.clone(),
            mcp_servers: vec![perac_spec.clone()],
            apply: true,
            ..Default::default()
        },
    )
    .expect("default target sync should succeed");

    assert!(
        sync_report
            .actions
            .iter()
            .all(|a| a.harness == HarnessKind::Claude),
        "expected actions only for detected claude harness, got: {:?}",
        sync_report.actions
    );
    for absent in [
        HarnessKind::Codex,
        HarnessKind::Cursor,
        HarnessKind::Gemini,
        HarnessKind::OpenCode,
        HarnessKind::Windsurf,
        HarnessKind::Cline,
        HarnessKind::Copilot,
    ] {
        assert!(
            !bases[&absent].exists(),
            "default sync must not create dir for uninstalled harness {absent}"
        );
    }

    let doc = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: Vec::new(),
            base_overrides: bases.clone(),
            expected_mcps: vec!["perac".to_string()],
            fix: false,
            apply: false,
        },
    )
    .expect("doctor audit should succeed");
    assert!(doc.ok, "unexpected doctor errors: {:?}", doc.errors);
    assert_eq!(doc.per_harness.len(), 8);
    for h in &doc.per_harness {
        if h.target == HarnessKind::Claude {
            assert!(h.present);
            assert_eq!(h.missing, 0);
        } else {
            assert!(!h.present, "{} should be absent", h.target);
            assert_eq!(h.missing, 0, "absent {} must have 0 missing", h.target);
            assert_eq!(h.expected, 0, "absent {} must have 0 expected", h.target);
        }
    }

    let guide_report = guide::diagnose(
        &ws,
        &GuideOptions {
            base_overrides: bases,
            include_usage: false,
            ..Default::default()
        },
    )
    .expect("guide diagnose should succeed");
    let wiring = guide_report
        .pillars
        .iter()
        .find(|p| p.pillar == "Wiring")
        .expect("Wiring pillar");
    assert_eq!(wiring.score, 20, "Wiring pillar penalized: {wiring:?}");
    assert_eq!(wiring.max_score, 20);

    // Fresh machine with zero existing harness roots falls back to the 4 core harnesses.
    let empty_home = tempfile::tempdir().unwrap();
    let empty_bases = make_eight_harness_bases(empty_home.path());
    let fresh_dry = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: Vec::new(),
            base_overrides: empty_bases,
            mcp_servers: vec![perac_spec],
            apply: false,
            ..Default::default()
        },
    )
    .unwrap();
    let targeted: std::collections::BTreeSet<HarnessKind> =
        fresh_dry.actions.iter().map(|a| a.harness).collect();
    assert_eq!(
        targeted,
        std::collections::BTreeSet::from([
            HarnessKind::Claude,
            HarnessKind::Codex,
            HarnessKind::Cursor,
            HarnessKind::Gemini,
        ])
    );

    // UsageSource parses and reports unsupported transcript scanning for the 4 new harnesses.
    for (raw, expected) in [
        ("opencode", UsageSource::OpenCode),
        ("windsurf", UsageSource::Windsurf),
        ("cline", UsageSource::Cline),
        ("copilot", UsageSource::Copilot),
    ] {
        assert_eq!(raw.parse::<UsageSource>().unwrap(), expected);
        assert_eq!(expected.to_string(), raw);
        let scan = usage::scan(
            &ws,
            &UsageOptions {
                source: expected,
                ..Default::default()
            },
        );
        assert_eq!(scan.unsupported_sources, vec![raw.to_string()]);
    }
}
