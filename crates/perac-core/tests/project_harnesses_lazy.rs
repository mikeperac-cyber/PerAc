use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use perac_core::budget;
use perac_core::doctor::{self, DoctorOptions};
use perac_core::guide::{self, GuideOptions};
use perac_core::harness::{self, HarnessKind, HarnessScope, McpCheckState, McpServerSpec};
use perac_core::link_state::LinkStatus;
use perac_core::project::{self, ProjectManifest};
use perac_core::starter;
use perac_core::sync::{
    self, LAZY_ROUTER_DESCRIPTION, LAZY_ROUTER_SKILL_NAME, SyncMode, SyncOptions,
};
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
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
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
            ..Default::default()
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
            ..Default::default()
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

#[test]
fn lazy_mode_syncs_router_stub_keeps_agents_and_passes_doctor() {
    let (_ws_dir, ws) = setup_eight_harness_workspace();
    let harness_root = tempfile::tempdir().unwrap();
    let bases = make_eight_harness_bases(harness_root.path());
    for kind in HarnessKind::ALL {
        fs::create_dir_all(&bases[&kind]).unwrap();
    }

    // Seed with Full mode first so we test cleanup of stale skills during Lazy mode --force.
    sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            mode: SyncMode::Full,
            apply: true,
            ..Default::default()
        },
    )
    .expect("initial full sync should succeed");
    assert!(
        bases[&HarnessKind::Claude]
            .join("skills/librarian")
            .exists()
    );
    assert!(
        bases[&HarnessKind::Cursor]
            .join("rules/librarian.mdc")
            .is_file()
    );

    // 1. Dry-run Lazy Mode must not create `.perac-generated` or mutate harnesses.
    let lazy_dry = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            mode: SyncMode::Lazy,
            force: true,
            apply: false,
            ..Default::default()
        },
    )
    .expect("lazy dry-run should succeed");
    assert!(!lazy_dry.apply);
    assert!(lazy_dry.actions.iter().all(|a| !a.applied));
    assert!(
        !ws.root().join(".perac-generated").exists(),
        "dry-run lazy sync must not create .perac-generated"
    );
    assert!(
        bases[&HarnessKind::Claude]
            .join("skills/librarian")
            .exists()
    );
    assert!(
        !bases[&HarnessKind::Claude]
            .join("skills/perac-router")
            .exists()
    );

    // 2. Apply Lazy Mode with `force: true` and empty `mcp_servers` (auto-registers built-in `perac` MCP).
    let lazy_applied = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            mode: SyncMode::Lazy,
            force: true,
            apply: true,
            ..Default::default()
        },
    )
    .expect("lazy apply should succeed");
    assert!(lazy_applied.apply);

    let generated_skill = ws.root().join(".perac-generated/perac-router/SKILL.md");
    assert!(generated_skill.is_file());
    let generated_fm =
        parse_frontmatter(&fs::read_to_string(&generated_skill).unwrap()).expect("router fm");
    assert_eq!(generated_fm["name"], LAZY_ROUTER_SKILL_NAME);
    assert_eq!(generated_fm["description"], LAZY_ROUTER_DESCRIPTION);

    // Verify token savings via budget::lazy_mode_tokens.
    let active_items = budget::carried(&budget::measure(&ws));
    let full_tokens = budget::total(&active_items);
    let lazy_tokens = budget::lazy_mode_tokens(&active_items);
    assert!(
        full_tokens > 700,
        "expected full tokens > 700, got {full_tokens}"
    );
    assert!(
        lazy_tokens < 250,
        "expected lazy tokens < 250, got {lazy_tokens}"
    );

    // Verify link-based harnesses: only `perac-router` for skills, agents kept, `perac` MCP registered.
    for kind in [
        HarnessKind::Claude,
        HarnessKind::Codex,
        HarnessKind::Gemini,
        HarnessKind::OpenCode,
    ] {
        let base = &bases[&kind];
        let router_dest = base.join("skills/perac-router");
        assert!(router_dest.join("SKILL.md").is_file());
        assert!(is_link_or_reparse(&router_dest));
        assert!(
            !base.join("skills/librarian").exists(),
            "{kind} stale skill should be removed in lazy --force"
        );
        assert!(
            !base.join("skills/code-review").exists(),
            "{kind} stale skill should be removed in lazy --force"
        );
        assert!(
            base.join("agents/cross-helper.md").exists(),
            "{kind} cross-helper agent must stay synced"
        );
        if kind != HarnessKind::OpenCode {
            assert!(
                base.join("agents/security-reviewer.md").exists(),
                "{kind} security-reviewer agent must stay synced"
            );
        }
        if kind == HarnessKind::Claude {
            assert!(
                base.join("agents/asset-auditor.md").exists(),
                "claude asset-auditor agent must stay synced"
            );
        }
        assert_eq!(
            harness::adapter(kind).inspect_mcp(base, "perac"),
            McpCheckState::Registered,
            "{kind} must auto-register perac MCP in lazy mode"
        );
    }

    // Verify generated-rule harnesses: only `perac-router` rule/instruction for skills, agents kept, MCP registered.
    assert!(
        bases[&HarnessKind::Cursor]
            .join("rules/perac-router.mdc")
            .is_file()
    );
    assert!(
        !bases[&HarnessKind::Cursor]
            .join("rules/librarian.mdc")
            .exists()
    );
    assert!(
        bases[&HarnessKind::Cursor]
            .join("rules/agent-security-reviewer.mdc")
            .is_file()
    );
    assert!(
        bases[&HarnessKind::Cursor]
            .join("rules/agent-cross-helper.mdc")
            .is_file()
    );
    assert!(
        bases[&HarnessKind::Windsurf]
            .join("rules/perac-router.md")
            .is_file()
    );
    assert!(
        !bases[&HarnessKind::Windsurf]
            .join("rules/librarian.md")
            .exists()
    );
    assert!(
        bases[&HarnessKind::Windsurf]
            .join("rules/agent-cross-helper.md")
            .is_file()
    );
    assert!(
        bases[&HarnessKind::Cline]
            .join("rules/perac-router.md")
            .is_file()
    );
    assert!(
        !bases[&HarnessKind::Cline]
            .join("rules/librarian.md")
            .exists()
    );
    assert!(
        bases[&HarnessKind::Copilot]
            .join("instructions/perac-router.instructions.md")
            .is_file()
    );
    assert!(
        !bases[&HarnessKind::Copilot]
            .join("instructions/librarian.instructions.md")
            .exists()
    );
    assert!(
        bases[&HarnessKind::Copilot]
            .join("agents/cross-helper.agent.md")
            .is_file()
    );

    // 3. Stateless doctor audit detects Lazy Mode without explicit flags or missing-skill errors.
    let doc_lazy = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            expected_mcps: Vec::new(),
            fix: false,
            apply: false,
        },
    )
    .expect("doctor audit in lazy mode should succeed");
    assert!(doc_lazy.ok, "doctor lazy errors: {:?}", doc_lazy.errors);
    for h in &doc_lazy.per_harness {
        assert!(h.present);
        assert_eq!(h.sync_mode, SyncMode::Lazy, "{} must be Lazy", h.target);
        assert_eq!(h.missing, 0, "{} missing", h.target);
        assert_eq!(h.orphan, 0, "{} orphan", h.target);
        assert_eq!(h.dangling, 0, "{} dangling", h.target);
        assert_eq!(h.drifted, 0, "{} drifted", h.target);
        assert_eq!(h.foreign, 0, "{} foreign", h.target);
    }

    let guide_lazy = guide::diagnose(
        &ws,
        &GuideOptions {
            base_overrides: bases.clone(),
            include_usage: false,
            ..Default::default()
        },
    )
    .expect("guide diagnose in lazy mode should succeed");
    let wiring = guide_lazy
        .pillars
        .iter()
        .find(|p| p.pillar == "Wiring")
        .unwrap();
    assert_eq!(
        wiring.score, 20,
        "Wiring pillar penalized in lazy mode: {wiring:?}"
    );

    // 4. Dry-run switch back to Full mode plans removal of `perac-router`, then apply cleans it up.
    let full_dry = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            mode: SyncMode::Full,
            apply: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        full_dry
            .actions
            .iter()
            .any(|a| a.asset == "skills/perac-router" && a.action == "would remove" && !a.applied)
    );
    assert!(
        bases[&HarnessKind::Claude]
            .join("skills/perac-router")
            .exists()
    );

    sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            mode: SyncMode::Full,
            apply: true,
            ..Default::default()
        },
    )
    .expect("switching back to full mode should succeed");

    for kind in HarnessKind::ALL {
        let dest = harness::adapter(kind)
            .asset_dest(
                &bases[&kind],
                AssetType::Skill,
                LAZY_ROUTER_SKILL_NAME,
                false,
            )
            .unwrap();
        assert!(
            fs::symlink_metadata(&dest).is_err(),
            "{kind} perac-router should be removed in Full mode"
        );
    }

    let doc_full = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases,
            expected_mcps: vec!["perac".to_string()],
            fix: false,
            apply: false,
        },
    )
    .unwrap();
    assert!(doc_full.ok, "doctor full errors: {:?}", doc_full.errors);
    for h in &doc_full.per_harness {
        assert_eq!(h.sync_mode, SyncMode::Full);
        assert_eq!(h.orphan, 0);
        assert_eq!(h.missing, 0);
    }
}

#[test]
fn project_detect_init_and_sync_materialize_portable_repo_overlay() {
    let (_ws_dir, ws) = setup_eight_harness_workspace();
    let repo_parent = tempfile::tempdir().unwrap();
    let proj_dir = repo_parent.path().join("my-app");
    fs::create_dir_all(proj_dir.join(".git")).unwrap();
    fs::create_dir_all(proj_dir.join(".github/workflows")).unwrap();
    fs::create_dir_all(proj_dir.join("crates/core")).unwrap();
    fs::write(
        proj_dir.join("Cargo.toml"),
        "[package]\nname = \"my-app\"\n",
    )
    .unwrap();
    fs::write(proj_dir.join("package.json"), "{\"name\":\"my-app\"}\n").unwrap();
    fs::write(proj_dir.join("Dockerfile"), "FROM rust:1.85\n").unwrap();

    // 1. Stack detection.
    let stack = project::detect_stack(&proj_dir, &ws);
    for expected in ["rust", "typescript-node", "docker", "github-actions"] {
        assert!(
            stack.detected_stacks.contains(&expected.to_string()),
            "missing stack {expected} in {:?}",
            stack.detected_stacks
        );
    }
    assert!(stack.recommended_profile.is_some());
    assert!(!stack.recommended_plugins.is_empty());
    assert!(!stack.recommended_skills.is_empty());

    // 2. Dry-run init_project does not write perac.toml; invalid version is rejected.
    let bad_manifest = ProjectManifest {
        version: 2,
        workspace: None,
        profile: Some("core-minimal".to_string()),
        plugins: vec!["quality-guard".to_string()],
        harnesses: vec![HarnessKind::Claude],
        sync_mode: SyncMode::Lazy,
        budget_max: Some(300),
        guardrails: None,
    };
    assert!(project::init_project(&proj_dir, &ws, &bad_manifest, false).is_err());

    // Add a plugin referencing `mcp/sqlite` so we verify profile + multi-plugin + workspace MCP union.
    fs::create_dir_all(ws.root().join("plugins/sqlite-tools")).unwrap();
    fs::write(
        ws.root().join("plugins/sqlite-tools/plugin.json"),
        r#"{"name":"sqlite-tools","version":"1.0.0","description":"SQLite MCP bundle","harnesses":["claude","cursor","opencode"],"skills":[],"agents":[],"mcp":["mcp/sqlite"]}"#,
    )
    .unwrap();

    let lazy_manifest = ProjectManifest {
        version: 1,
        workspace: None,
        profile: Some("core-minimal".to_string()),
        plugins: vec!["quality-guard".to_string(), "sqlite-tools".to_string()],
        harnesses: vec![
            HarnessKind::Claude,
            HarnessKind::Cursor,
            HarnessKind::OpenCode,
        ],
        sync_mode: SyncMode::Lazy,
        budget_max: Some(300),
        guardrails: Some("policies/guardrails.toml".to_string()),
    };
    let (manifest_path, rendered_toml, wrote_dry) =
        project::init_project(&proj_dir, &ws, &lazy_manifest, false).unwrap();
    assert_eq!(manifest_path, proj_dir.join("perac.toml"));
    assert!(!wrote_dry);
    assert!(!manifest_path.exists());
    assert!(rendered_toml.contains("sync_mode = \"lazy\""));

    let (_, _, wrote_live) = project::init_project(&proj_dir, &ws, &lazy_manifest, true).unwrap();
    assert!(wrote_live);
    assert!(manifest_path.is_file());
    assert_eq!(
        project::load_manifest(&proj_dir).unwrap(),
        Some(lazy_manifest.clone())
    );

    // Upward discovery from nested subdir finds proj_dir; stops at `.git` root of isolated child repo.
    let (found_dir, found_manifest) =
        project::find_project_manifest(&proj_dir.join("crates/core")).expect("find manifest");
    assert_eq!(found_dir, proj_dir);
    assert_eq!(found_manifest, lazy_manifest);

    let isolated_repo = repo_parent.path().join("outer/inner");
    fs::create_dir_all(isolated_repo.join(".git")).unwrap();
    fs::create_dir_all(isolated_repo.join("sub")).unwrap();
    // Place perac.toml ABOVE `.git` root — upward search from `inner/sub` must stop at `inner/.git`!
    fs::write(
        repo_parent.path().join("outer/perac.toml"),
        "version = 1\nsync_mode = \"full\"\n",
    )
    .unwrap();
    assert!(project::find_project_manifest(&isolated_repo.join("sub")).is_none());

    // 3. Dry-run project sync never writes project harness directories; computes full vs carried tokens.
    let dry_proj = project::sync_project(&ws, &proj_dir, false, false).unwrap();
    assert_eq!(dry_proj.sync_mode, SyncMode::Lazy);
    assert!(!dry_proj.sync.apply);
    assert!(dry_proj.full_tokens > 300);
    assert!(dry_proj.carried_tokens < 250);
    assert!(dry_proj.budget_ok);
    assert!(!proj_dir.join(".claude").exists());
    assert!(!proj_dir.join(".mcp.json").exists());

    // 4. Live project sync materializes portable non-symlink files and project-scoped MCP configs.
    let live_proj = project::sync_project(&ws, &proj_dir, true, false).unwrap();
    assert!(live_proj.sync.apply);
    assert!(live_proj.budget_ok);

    let claude_router = proj_dir.join(".claude/skills/perac-router");
    let claude_agent = proj_dir.join(".claude/agents/security-reviewer.md");
    assert!(claude_router.join("SKILL.md").is_file());
    assert!(claude_agent.is_file());
    assert!(!is_link_or_reparse(&claude_router));
    assert!(!is_link_or_reparse(&claude_agent));

    let mcp_json_path = proj_dir.join(".mcp.json");
    assert!(mcp_json_path.is_file());
    let mcp_raw = fs::read_to_string(&mcp_json_path).unwrap();
    let mcp_val: serde_json::Value = serde_json::from_str(&mcp_raw).unwrap();
    assert_eq!(mcp_val["mcpServers"]["perac"]["command"], "perac");
    assert_eq!(mcp_val["mcpServers"]["sqlite"]["command"], "uvx");

    assert!(proj_dir.join(".cursor/rules/perac-router.mdc").is_file());
    assert!(
        proj_dir
            .join(".cursor/rules/agent-security-reviewer.mdc")
            .is_file()
    );
    assert!(proj_dir.join("opencode.json").is_file());

    // 5. Switch to Full mode with tight budget_max -> creates backup of perac.toml,
    // removes perac-router, copies union of profile + plugin skills as regular files, and sets budget_ok = false.
    let full_manifest = ProjectManifest {
        version: 1,
        workspace: None,
        profile: Some("core-minimal".to_string()),
        plugins: vec!["quality-guard".to_string()],
        harnesses: vec![HarnessKind::Claude, HarnessKind::Cursor],
        sync_mode: SyncMode::Full,
        budget_max: Some(100),
        guardrails: None,
    };
    let (_, _, wrote_full) = project::init_project(&proj_dir, &ws, &full_manifest, true).unwrap();
    assert!(wrote_full);
    let has_toml_bak = fs::read_dir(&proj_dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with("perac.toml.bak-")
    });
    assert!(has_toml_bak, "expected perac.toml.bak-* backup");

    let full_proj = project::sync_project(&ws, &proj_dir, true, true).unwrap();
    assert_eq!(full_proj.sync_mode, SyncMode::Full);
    assert_eq!(full_proj.carried_tokens, full_proj.full_tokens);
    assert!(!full_proj.budget_ok);
    assert!(!proj_dir.join(".claude/skills/perac-router").exists());
    assert!(!proj_dir.join(".cursor/rules/perac-router.mdc").exists());

    // Union of `core-minimal` (librarian) + `quality-guard` (security-audit, security-reviewer) copied!
    let claude_lib = proj_dir.join(".claude/skills/librarian");
    let claude_sec = proj_dir.join(".claude/skills/security-audit");
    assert!(claude_lib.join("SKILL.md").is_file());
    assert!(claude_sec.join("SKILL.md").is_file());
    assert!(!is_link_or_reparse(&claude_lib));
    assert!(!is_link_or_reparse(&claude_sec));
    assert!(proj_dir.join(".cursor/rules/librarian.mdc").is_file());
    assert!(proj_dir.join(".cursor/rules/security-audit.mdc").is_file());
}

#[test]
fn find_project_manifest_handles_relative_and_unnormalized_paths() {
    struct CwdGuard {
        original: PathBuf,
    }
    impl CwdGuard {
        fn enter(target: &Path) -> Self {
            let original = std::env::current_dir().unwrap();
            std::env::set_current_dir(target).unwrap();
            Self { original }
        }
    }
    impl Drop for CwdGuard {
        fn drop(&mut self) {
            let _ = std::env::set_current_dir(&self.original);
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let repo_parent = tmp.path();
    let proj_dir = repo_parent.join("proj");
    let deep_dir = proj_dir.join("crates/core/src");
    fs::create_dir_all(&deep_dir).unwrap();

    let manifest = ProjectManifest {
        version: 1,
        workspace: None,
        profile: None,
        plugins: Vec::new(),
        harnesses: vec![HarnessKind::Claude],
        sync_mode: SyncMode::Lazy,
        budget_max: None,
        guardrails: None,
    };
    let ws_dir = tempfile::tempdir().unwrap();
    let ws = starter::init_workspace(ws_dir.path(), false).unwrap();
    project::init_project(&proj_dir, &ws, &manifest, true).unwrap();

    let canon_proj = fs::canonicalize(&proj_dir).unwrap();

    // Unnormalized `..` collapsing inside project finds `proj_dir`.
    let (found_dotdot, _) =
        project::find_project_manifest(&proj_dir.join("crates/core/..")).expect("find via ..");
    assert_eq!(fs::canonicalize(&found_dotdot).unwrap(), canon_proj);

    // `crates/core/../..` resolves to `proj_dir` itself.
    let (found_root_dotdot, _) =
        project::find_project_manifest(&proj_dir.join("crates/core/../.."))
            .expect("find via ../..");
    assert_eq!(fs::canonicalize(&found_root_dotdot).unwrap(), canon_proj);

    // Unnormalized `..` resolving ABOVE `proj_dir` (`repo_parent`) must NOT falsely match `proj_dir/perac.toml`.
    assert!(
        project::find_project_manifest(&proj_dir.join("crates/core/../../..")).is_none(),
        "path resolving above proj_dir must not match proj_dir/perac.toml"
    );

    // Relative paths (`.`, `""`, and `core/src`) from nested subdirectory walk upward to `proj_dir`.
    {
        let _cwd = CwdGuard::enter(&deep_dir);
        let (found_dot, m_dot) =
            project::find_project_manifest(Path::new(".")).expect("find from '.'");
        assert_eq!(fs::canonicalize(&found_dot).unwrap(), canon_proj);
        assert_eq!(m_dot, manifest);

        let (found_empty, _) =
            project::find_project_manifest(Path::new("")).expect("find from empty path");
        assert_eq!(fs::canonicalize(&found_empty).unwrap(), canon_proj);
    }

    {
        let _cwd = CwdGuard::enter(&proj_dir.join("crates"));
        let (found_rel, _) = project::find_project_manifest(Path::new("core/./src"))
            .expect("find from 'core/./src'");
        assert_eq!(fs::canonicalize(&found_rel).unwrap(), canon_proj);
    }
}

#[test]
fn lazy_mode_doctor_detects_drift_and_deleted_generated_dir_and_heals_with_fix() {
    let (_ws_dir, ws) = setup_eight_harness_workspace();
    let harness_root = tempfile::tempdir().unwrap();
    let bases = make_eight_harness_bases(harness_root.path());
    for kind in HarnessKind::ALL {
        fs::create_dir_all(&bases[&kind]).unwrap();
    }

    sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            mode: SyncMode::Lazy,
            apply: true,
            ..Default::default()
        },
    )
    .expect("lazy sync apply should succeed");

    // 1. Drift generated-rule `perac-router` files on Cursor & Windsurf.
    let cursor_router = bases[&HarnessKind::Cursor].join("rules/perac-router.mdc");
    let windsurf_router = bases[&HarnessKind::Windsurf].join("rules/perac-router.md");
    fs::write(&cursor_router, "tampered cursor router").unwrap();
    fs::write(&windsurf_router, "tampered windsurf router").unwrap();

    // 2. Delete `.perac-generated/` so link-based `perac-router` links become dangling too.
    fs::remove_dir_all(ws.root().join(".perac-generated")).unwrap();

    let diag = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            expected_mcps: vec!["perac".to_string()],
            fix: true,
            apply: false,
        },
    )
    .expect("doctor dry-run fix should succeed");
    assert!(!diag.ok);
    for h in &diag.per_harness {
        assert_eq!(
            h.sync_mode,
            SyncMode::Lazy,
            "{} must stay in Lazy mode even when perac-router is drifted/dangling",
            h.target
        );
        assert_eq!(
            h.missing, 0,
            "{} must not misclassify all skills as missing",
            h.target
        );
    }
    assert!(diag.repairs.iter().any(|r| r.harness == HarnessKind::Cursor
        && r.asset == "skills/perac-router"
        && !r.applied));
    assert!(diag.repairs.iter().any(|r| r.harness == HarnessKind::Claude
        && r.asset == "skills/perac-router"
        && !r.applied));
    // Dry-run must not recreate `.perac-generated/` or mutate tampered files.
    assert!(!ws.root().join(".perac-generated").exists());
    assert_eq!(
        fs::read_to_string(&cursor_router).unwrap(),
        "tampered cursor router"
    );

    // 3. Apply repairs: regenerates generated rules with backup and re-links dangling routers.
    let healed = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases.clone(),
            expected_mcps: vec!["perac".to_string()],
            fix: true,
            apply: true,
        },
    )
    .expect("doctor --fix --apply should heal lazy mode");
    assert!(
        healed.ok,
        "doctor errors after healing: {:?}",
        healed.errors
    );
    assert!(
        ws.root()
            .join(".perac-generated/perac-router/SKILL.md")
            .is_file()
    );
    for h in &healed.per_harness {
        assert_eq!(h.sync_mode, SyncMode::Lazy);
        assert_eq!(h.missing, 0, "{} missing after fix", h.target);
        assert_eq!(h.dangling, 0, "{} dangling after fix", h.target);
        assert_eq!(h.drifted, 0, "{} drifted after fix", h.target);
        assert_eq!(h.orphan, 0, "{} orphan after fix", h.target);
    }
    assert!(
        healed
            .repairs
            .iter()
            .any(|r| r.harness == HarnessKind::Cursor && r.applied && r.backup.is_some())
    );
    assert!(
        healed
            .repairs
            .iter()
            .any(|r| r.harness == HarnessKind::Windsurf && r.applied && r.backup.is_some())
    );
    assert!(
        healed
            .repairs
            .iter()
            .any(|r| r.harness == HarnessKind::Claude && r.applied && r.action == "re-linked")
    );

    // Subsequent clean doctor check stays green in Lazy Mode.
    let verified = doctor::audit(
        &ws,
        &DoctorOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: bases,
            expected_mcps: vec!["perac".to_string()],
            fix: false,
            apply: false,
        },
    )
    .unwrap();
    assert!(verified.ok, "verified errors: {:?}", verified.errors);
    assert!(
        verified
            .per_harness
            .iter()
            .all(|h| h.sync_mode == SyncMode::Lazy)
    );
}
