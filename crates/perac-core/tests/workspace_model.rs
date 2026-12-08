use std::fs;
use std::path::{Path, PathBuf};

use perac_core::{
    AssetType, Catalog, HARNESS_NAMES, IndexRow, IndexTable, Profile, Status, Workspace,
    parse_frontmatter,
};

fn link_dir_for_test(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_dir(target, link).is_ok()
            || std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &link.to_string_lossy(),
                    &target.to_string_lossy(),
                ])
                .output()
                .is_ok_and(|o| o.status.success())
    }
}

#[test]
fn frontmatter_and_index_escaped_pipes_roundtrip() {
    let fm = parse_frontmatter("---\nname: demo\ndescription: \"Use when a | b\"\n---\n# Body\n")
        .expect("frontmatter should parse");
    assert_eq!(fm.get("name").map(String::as_str), Some("demo"));
    assert_eq!(
        fm.get("description").map(String::as_str),
        Some("Use when a | b")
    );

    let crlf = parse_frontmatter("---\r\nname: 'crlf'\r\n# comment\r\nempty:\r\n---\r\nBody")
        .expect("CRLF frontmatter should parse");
    assert_eq!(crlf.get("name").map(String::as_str), Some("crlf"));
    assert!(!crlf.contains_key("empty"));
    assert!(parse_frontmatter("no frontmatter here").is_none());
    assert!(parse_frontmatter("---\nname: unclosed\n").is_none());

    let md = "# Index\n\nIntro prose stays intact.\n\n| Type | Name | Path | What it's for | Harnesses | Status |\n| --- | --- | --- | --- | --- | --- |\n| skill | demo | skills/demo | Use when a \\| b | claude, cursor | active |\n\nFooter note.\n";
    let mut table = IndexTable::parse(md);
    assert_eq!(table.rows.len(), 1);
    assert_eq!(table.rows[0].description, "Use when a | b");
    assert_eq!(table.rows[0].status, Status::Active);
    assert_eq!(
        table.harnesses_for("skills/demo"),
        Some(vec!["claude".to_string(), "cursor".to_string()])
    );
    assert!(table.supports("claude", "skills/demo"));
    assert!(!table.supports("codex", "skills/demo"));
    assert!(table.supports("codex", "skills/uncatalogued"));

    let rendered = table.render();
    assert!(rendered.contains("Intro prose stays intact."));
    assert!(rendered.contains("Footer note."));
    assert!(rendered.contains("Use when a \\| b"));
    let reparsed = IndexTable::parse(&rendered);
    assert_eq!(reparsed.rows, table.rows);
    assert_eq!(reparsed.render(), rendered);

    assert!(table.has_path("skills/demo"));
    assert!(!table.has_path("skills/demo-extra"));
    assert_eq!(table.status_for("skills/demo"), Some(Status::Active));
    assert_eq!(table.status_for("skills/missing"), None);

    assert!(
        table
            .set_status("skills/demo", Status::Trial)
            .expect("set_status should succeed")
    );
    assert!(
        !table
            .set_status("skills/demo", Status::Trial)
            .expect("unchanged status should return false")
    );
    assert_eq!(table.status_for("skills/demo"), Some(Status::Trial));

    let added = table.append_row(IndexRow {
        asset_type: "agent".to_string(),
        name: "critic".to_string(),
        path: "agents/critic.md".to_string(),
        description: "Use when auditing | diffs".to_string(),
        harnesses: "—".to_string(),
        status: Status::Active,
    });
    assert!(added);
    assert!(!table.append_row(IndexRow {
        asset_type: "agent".to_string(),
        name: "critic".to_string(),
        path: "agents/critic.md".to_string(),
        description: "duplicate".to_string(),
        harnesses: "—".to_string(),
        status: Status::Active,
    }));
    assert_eq!(table.harnesses_for("agents/critic.md"), None);
    assert!(table.supports("gemini", "agents/critic.md"));

    let legacy_md = "| Type | Name | Path | What it's for | Harnesses |\n| --- | --- | --- | --- | --- |\n| skill | search | skills/search | Use when searching. | claude |\n";
    let legacy = IndexTable::parse(legacy_md);
    assert_eq!(legacy.rows[0].status, Status::Active);
    let legacy_rendered = legacy.render();
    assert!(legacy_rendered.lines().next().unwrap().contains("Status"));

    let bad_status_md = "| Type | Name | Path | What it's for | Harnesses | Status |\n| --- | --- | --- | --- | --- | --- |\n| skill | bad | skills/bad | Use when bad. | claude | retired |\n";
    let mut bad_status = IndexTable::parse(bad_status_md);
    assert_eq!(
        bad_status.invalid_statuses(),
        &[("skills/bad".to_string(), "retired".to_string())]
    );
    assert!(bad_status.set_status("skills/bad", Status::Active).unwrap());
    assert!(bad_status.invalid_statuses().is_empty());

    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(dir.path().to_path_buf()).unwrap();
    table.save(&ws).expect("save INDEX.md");
    let loaded = IndexTable::load(&ws).expect("load INDEX.md");
    assert_eq!(loaded.rows, table.rows);
}

#[test]
fn confine_rejects_traversal_and_absolute_paths() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(dir.path().to_path_buf()).unwrap();

    assert!(ws.confine("").is_err());
    assert!(ws.confine(".").is_err());
    assert!(ws.confine("-flag").is_err());
    assert!(ws.confine("../secret.txt").is_err());
    assert!(ws.confine("skills/../../secret.txt").is_err());
    assert!(ws.confine("/etc/passwd").is_err());
    assert!(ws.confine("\\etc\\passwd").is_err());
    assert!(ws.confine("C:\\Windows\\System32").is_err());

    let confined = ws
        .confine("skills/demo/SKILL.md")
        .expect("valid relative path should succeed");
    assert_eq!(ws.rel(&confined), "skills/demo/SKILL.md");

    // Verify symlink escape detection when OS permits creating symlinks
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.txt");
    fs::write(&secret, "top-secret").unwrap();
    let skills_dir = dir.path().join("skills");
    fs::create_dir_all(&skills_dir).unwrap();
    let escape_link = skills_dir.join("escape");

    let link_created = link_dir_for_test(outside.path(), &escape_link);

    assert!(
        link_created,
        "test requires symlink or Windows junction support"
    );
    assert!(ws.confine("skills/escape/secret.txt").is_err());
}

#[test]
fn profile_select_expands_wildcard_and_flags_unknowns() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("skills/alpha")).unwrap();
    fs::write(
        root.join("skills/alpha/SKILL.md"),
        "---\nname: alpha\ndescription: Use when testing alpha.\n---\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("skills/_template")).unwrap();
    fs::write(
        root.join("skills/_template/SKILL.md"),
        "---\nname: _template\ndescription: Template.\n---\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("agents")).unwrap();
    fs::write(
        root.join("agents/reviewer.md"),
        "---\nname: reviewer\ndescription: Use when reviewing.\n---\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("profiles")).unwrap();
    fs::write(
        root.join("profiles/all.json"),
        r#"{"description":"All","skills":["*"],"agents":["*"],"mcp":[]}"#,
    )
    .unwrap();
    fs::write(
        root.join("profiles/bad.json"),
        r#"{"description":"Bad","skills":["ghost"],"agents":["missing"],"mcp":["phantom"]}"#,
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    assert_eq!(
        Profile::available(&ws),
        vec!["all".to_string(), "bad".to_string()]
    );

    let all = Profile::load(&ws, "all").unwrap();
    assert_eq!(all.select(&ws, AssetType::Skill), vec!["alpha".to_string()]);
    assert_eq!(
        all.select(&ws, AssetType::Agent),
        vec!["reviewer".to_string()]
    );
    assert!(all.select(&ws, AssetType::Mcp).is_empty());
    assert!(all.select(&ws, AssetType::Plugin).is_empty());
    assert!(all.unknown_entries(&ws).is_empty());

    let bad = Profile::load(&ws, "bad").unwrap();
    let unknowns = bad.unknown_entries(&ws);
    assert_eq!(unknowns.len(), 3);
    assert!(unknowns.iter().any(|u| u.contains("ghost")));
    assert!(unknowns.iter().any(|u| u.contains("missing")));
    assert!(unknowns.iter().any(|u| u.contains("phantom")));
    assert!(Profile::load(&ws, "nonexistent").is_err());
}

#[test]
fn starter_template_loads_all_skills_and_agent() {
    let starter_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/starter");
    let ws = Workspace::open(starter_root).expect("open templates/starter");

    let assets = Catalog::assets(&ws);
    let skills: Vec<_> = assets
        .iter()
        .filter(|a| a.asset_type == AssetType::Skill)
        .collect();
    let agents: Vec<_> = assets
        .iter()
        .filter(|a| a.asset_type == AssetType::Agent)
        .collect();
    let plugins: Vec<_> = assets
        .iter()
        .filter(|a| a.asset_type == AssetType::Plugin)
        .collect();
    assert_eq!(skills.len(), 19);
    assert_eq!(agents.len(), 3);
    assert_eq!(
        agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        vec!["asset-auditor", "evolution-coach", "security-reviewer"]
    );
    assert_eq!(plugins.len(), 4);
    assert_eq!(
        plugins.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        vec![
            "architecture-ops",
            "build",
            "quality-guard",
            "self-evolution"
        ]
    );
    assert!(assets.iter().all(|a| !a.name.starts_with('_')));

    let table = IndexTable::load(&ws).expect("load starter INDEX.md");
    assert!(!table.has_path("mcp/perac"));
    assert!(!table.has_path("mcp/_template"));
    assert!(!table.has_path("plugins/_template"));
    assert!(table.has_path("plugins/build"));
    assert!(table.has_path("plugins/quality-guard"));
    assert!(table.has_path("plugins/architecture-ops"));
    assert!(table.has_path("plugins/self-evolution"));
    for asset in &assets {
        assert!(
            table.has_path(&asset.path),
            "missing INDEX.md row for {}",
            asset.path
        );
    }

    let profiles = Profile::available(&ws);
    assert_eq!(
        profiles,
        vec![
            "all".to_string(),
            "build".to_string(),
            "core-minimal".to_string(),
            "security".to_string(),
            "web".to_string(),
        ]
    );
    for profile_name in profiles {
        let profile = Profile::load(&ws, &profile_name).unwrap();
        assert!(
            profile.unknown_entries(&ws).is_empty(),
            "profile {} has unknown entries: {:?}",
            profile_name,
            profile.unknown_entries(&ws)
        );
    }

    let librarian_text =
        fs::read_to_string(ws.confine("skills/librarian/SKILL.md").unwrap()).unwrap();
    let librarian_fm = parse_frontmatter(&librarian_text).unwrap();
    assert!(!librarian_fm.contains_key("pipeline"));
}

#[test]
fn catalog_and_workspace_helpers_behave_consistently() {
    assert_eq!(
        HARNESS_NAMES,
        &[
            "claude", "codex", "cursor", "gemini", "opencode", "windsurf", "cline", "copilot"
        ]
    );
    assert!(Catalog::is_valid_name("alpha-1"));
    assert!(!Catalog::is_valid_name("_template"));
    assert!(!Catalog::is_valid_name("-bad"));
    assert!(!Catalog::is_valid_name("Bad"));
    assert!(!Catalog::is_valid_name(""));

    assert_eq!(Catalog::path_of(AssetType::Skill, "demo"), "skills/demo");
    assert_eq!(
        Catalog::path_of(AssetType::Agent, "critic"),
        "agents/critic.md"
    );
    assert_eq!(Catalog::path_of(AssetType::Mcp, "notes"), "mcp/notes");
    assert_eq!(
        Catalog::path_of(AssetType::Plugin, "bundle"),
        "plugins/bundle"
    );

    let explicit = PathBuf::from("/custom/ws");
    assert_eq!(Workspace::resolve_default(Some(explicit.clone())), explicit);

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("skills/incomplete")).unwrap();
    fs::create_dir_all(root.join("skills/.hidden")).unwrap();
    fs::write(root.join("skills/README.md"), "# Skills").unwrap();
    fs::create_dir_all(root.join("mcp/server-a")).unwrap();
    fs::write(
        root.join("mcp/server-a/package.json"),
        r#"{"name":"server-a","version":"0.1.0","description":"MCP server A"}"#,
    )
    .unwrap();
    fs::create_dir_all(root.join("plugins/pack-a")).unwrap();
    fs::write(
        root.join("plugins/pack-a/plugin.json"),
        r#"{"name":"pack-a","version":"0.1.0","description":"Plugin pack A"}"#,
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    assert_eq!(Catalog::names(&ws, AssetType::Skill), vec!["incomplete"]);
    assert!(!Catalog::exists(&ws, AssetType::Skill, "incomplete"));
    assert!(Catalog::exists(&ws, AssetType::Mcp, "server-a"));
    assert!(Catalog::exists(&ws, AssetType::Plugin, "pack-a"));
    assert_eq!(
        Catalog::describe(&ws, AssetType::Mcp, "server-a").as_deref(),
        Some("MCP server A")
    );
    assert_eq!(
        Catalog::describe(&ws, AssetType::Plugin, "pack-a").as_deref(),
        Some("Plugin pack A")
    );
}

#[test]
fn catalog_names_and_profile_available_reject_escaping_links() {
    let outside = tempfile::tempdir().unwrap();
    let ext_skill = outside.path().join("ext-skill");
    fs::create_dir_all(&ext_skill).unwrap();
    fs::write(
        ext_skill.join("SKILL.md"),
        "---\nname: escape\ndescription: Use when escaping.\n---\n",
    )
    .unwrap();

    let ext_skills_dir = outside.path().join("skills-dir");
    fs::create_dir_all(ext_skills_dir.join("stolen")).unwrap();
    fs::write(
        ext_skills_dir.join("stolen/SKILL.md"),
        "---\nname: stolen\ndescription: Use when stolen.\n---\n",
    )
    .unwrap();

    let ext_profiles_dir = outside.path().join("profiles-dir");
    fs::create_dir_all(&ext_profiles_dir).unwrap();
    fs::write(
        ext_profiles_dir.join("stolen.json"),
        r#"{"description":"Stolen","skills":["*"]}"#,
    )
    .unwrap();

    let ext_profile_file = outside.path().join("ext-profile.json");
    fs::write(
        &ext_profile_file,
        r#"{"description":"External","skills":["*"]}"#,
    )
    .unwrap();

    let ext_agent_file = outside.path().join("ext-agent.md");
    fs::write(
        &ext_agent_file,
        "---\nname: escape\ndescription: Use when escaping.\n---\n",
    )
    .unwrap();

    // Case 1: Escaping entry inside valid category directories.
    let ws1_dir = tempfile::tempdir().unwrap();
    let ws1_root = ws1_dir.path();
    fs::create_dir_all(ws1_root.join("skills/local")).unwrap();
    fs::write(
        ws1_root.join("skills/local/SKILL.md"),
        "---\nname: local\ndescription: Use when local.\n---\n",
    )
    .unwrap();
    fs::create_dir_all(ws1_root.join("agents")).unwrap();
    fs::write(
        ws1_root.join("agents/local.md"),
        "---\nname: local\ndescription: Use when local agent.\n---\n",
    )
    .unwrap();
    fs::create_dir_all(ws1_root.join("profiles")).unwrap();
    fs::write(
        ws1_root.join("profiles/local.json"),
        r#"{"description":"Local","skills":["*"]}"#,
    )
    .unwrap();

    assert!(
        link_dir_for_test(&ext_skill, &ws1_root.join("skills/escape")),
        "test requires symlink or Windows junction support"
    );

    #[cfg(unix)]
    let file_links_ok =
        std::os::unix::fs::symlink(&ext_profile_file, ws1_root.join("profiles/escape.json"))
            .is_ok()
            && std::os::unix::fs::symlink(&ext_agent_file, ws1_root.join("agents/escape.md"))
                .is_ok();
    #[cfg(windows)]
    let file_links_ok = std::os::windows::fs::symlink_file(
        &ext_profile_file,
        ws1_root.join("profiles/escape.json"),
    )
    .is_ok()
        && std::os::windows::fs::symlink_file(&ext_agent_file, ws1_root.join("agents/escape.md"))
            .is_ok();

    let ws1 = Workspace::open(ws1_root.to_path_buf()).unwrap();
    assert_eq!(Catalog::names(&ws1, AssetType::Skill), vec!["local"]);
    assert!(
        Catalog::assets(&ws1)
            .iter()
            .all(|asset| asset.name != "escape")
    );
    let local_profile = Profile::load(&ws1, "local").unwrap();
    assert_eq!(local_profile.select(&ws1, AssetType::Skill), vec!["local"]);
    if file_links_ok {
        assert_eq!(Catalog::names(&ws1, AssetType::Agent), vec!["local"]);
        assert_eq!(Profile::available(&ws1), vec!["local"]);
    }

    // Case 2: Entire category directories (`skills/` and `profiles/`) are escaping links.
    let ws2_dir = tempfile::tempdir().unwrap();
    let ws2_root = ws2_dir.path();
    assert!(
        link_dir_for_test(&ext_skills_dir, &ws2_root.join("skills")),
        "test requires symlink or Windows junction support"
    );
    assert!(
        link_dir_for_test(&ext_profiles_dir, &ws2_root.join("profiles")),
        "test requires symlink or Windows junction support"
    );

    let ws2 = Workspace::open(ws2_root.to_path_buf()).unwrap();
    assert!(Catalog::names(&ws2, AssetType::Skill).is_empty());
    assert!(Catalog::assets(&ws2).is_empty());
    assert!(Profile::available(&ws2).is_empty());
}

#[test]
fn starter_init_workspace_creates_empty_or_starter_without_clobbering() {
    let dir = tempfile::tempdir().unwrap();
    let empty_dest = dir.path().join("empty");
    let ws_empty = perac_core::starter::init_workspace(&empty_dest, false).unwrap();
    assert!(empty_dest.join("INDEX.md").is_file());
    assert!(empty_dest.join("skills").is_dir());
    assert!(empty_dest.join("agents").is_dir());
    assert!(empty_dest.join("profiles").is_dir());
    assert!(empty_dest.join("evals/tasks").is_dir());
    assert!(empty_dest.join("evals/routes").is_dir());
    assert!(empty_dest.join("evals/results").is_dir());
    assert!(perac_core::checks::run(&ws_empty).ok);

    let starter_dest = dir.path().join("starter");
    fs::create_dir_all(starter_dest.join("skills/code-review")).unwrap();
    fs::write(
        starter_dest.join("skills/code-review/SKILL.md"),
        "---\nname: code-review\ndescription: Use when custom reviewing.\nevals: none\n---\n",
    )
    .unwrap();
    let (ws_starter, init_res) =
        perac_core::starter::init_workspace_detailed(&starter_dest, true).unwrap();
    assert!(
        init_res
            .skipped
            .contains(&"skills/code-review/SKILL.md".to_string())
    );
    assert!(init_res.created.contains(&"INDEX.md".to_string()));
    assert!(
        fs::read_to_string(starter_dest.join("skills/code-review/SKILL.md"))
            .unwrap()
            .contains("custom reviewing")
    );
    assert_eq!(Catalog::names(&ws_starter, AssetType::Skill).len(), 19);
    assert_eq!(Catalog::names(&ws_starter, AssetType::Agent).len(), 3);
    assert_eq!(Catalog::names(&ws_starter, AssetType::Plugin).len(), 4);
}

#[test]
fn configure_git_hook_ignores_ancestor_repo_and_handles_dangling_links() {
    let tmp = tempfile::tempdir().unwrap();

    // 1. Nested workspace inside a parent git repository must NOT mutate parent repo hooksPath
    let parent_repo = tmp.path().join("parent-repo");
    fs::create_dir_all(&parent_repo).unwrap();
    let git_ok = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&parent_repo)
        .status()
        .is_ok_and(|s| s.success());
    assert!(git_ok, "git init failed");

    let sub_ws_dir = parent_repo.join("sub-workspace");
    let sub_ws = perac_core::starter::init_workspace(&sub_ws_dir, false).unwrap();
    let sub_report = perac_core::starter::configure_git_hook(&sub_ws, true);
    assert!(sub_report.ok);
    assert!(!sub_report.enabled);
    assert!(!sub_report.applied);
    assert!(sub_report.status.contains("parent git repository"));
    assert!(!sub_ws_dir.join("hooks/pre-commit").exists());

    let parent_cfg = std::process::Command::new("git")
        .args(["config", "--get", "core.hooksPath"])
        .current_dir(&parent_repo)
        .output()
        .unwrap();
    assert!(
        !parent_cfg.status.success()
            || String::from_utf8_lossy(&parent_cfg.stdout)
                .trim()
                .is_empty(),
        "ancestor git core.hooksPath must stay unset"
    );

    // 2. Dangling links at hooks/pre-commit (escaping or internal) must not be followed or overwritten
    let root_repo = tmp.path().join("root-repo");
    let root_ws = perac_core::starter::init_workspace(&root_repo, false).unwrap();
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root_repo)
            .status()
            .is_ok_and(|s| s.success())
    );
    fs::create_dir_all(root_repo.join("hooks")).unwrap();
    let outside_target = tmp.path().join("outside-target");
    fs::create_dir_all(&outside_target).unwrap();
    let hook_path = root_repo.join("hooks/pre-commit");
    assert!(link_dir_for_test(&outside_target, &hook_path));
    fs::remove_dir(&outside_target).unwrap();

    let escape_report = perac_core::starter::configure_git_hook(&root_ws, true);
    assert!(!escape_report.ok);
    assert!(!escape_report.applied);

    #[cfg(windows)]
    let _ = fs::remove_dir(&hook_path);
    #[cfg(unix)]
    let _ = fs::remove_file(&hook_path);

    let inside_target = root_repo.join("inside-gone");
    fs::create_dir_all(&inside_target).unwrap();
    assert!(link_dir_for_test(&inside_target, &hook_path));
    fs::remove_dir(&inside_target).unwrap();

    let internal_report = perac_core::starter::configure_git_hook(&root_ws, true);
    assert!(!internal_report.ok);
    assert!(!internal_report.applied);
    assert!(internal_report.status.contains("symlink"));
}

#[test]
fn catalog_and_profile_support_cargo_toml_mcp_servers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("mcp/rust-server")).unwrap();
    fs::write(
        root.join("mcp/rust-server/Cargo.toml"),
        "[package]\nname = \"rust-server\"\nversion = \"0.1.0\"\ndescription = \"Rust MCP server\"\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("profiles")).unwrap();
    fs::write(
        root.join("profiles/rust-only.json"),
        r#"{"description":"Rust MCP","skills":[],"agents":[],"mcp":["rust-server"]}"#,
    )
    .unwrap();
    fs::write(
        root.join("profiles/missing.json"),
        r#"{"description":"Missing MCP","skills":[],"agents":[],"mcp":["ghost-server"]}"#,
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    assert!(Catalog::exists(&ws, AssetType::Mcp, "rust-server"));
    assert_eq!(
        Catalog::describe(&ws, AssetType::Mcp, "rust-server").as_deref(),
        Some("Rust MCP server")
    );
    let assets = Catalog::assets(&ws);
    assert_eq!(assets.len(), 1);
    assert_eq!(assets[0].asset_type, AssetType::Mcp);
    assert_eq!(assets[0].name, "rust-server");
    assert_eq!(assets[0].path, "mcp/rust-server");
    assert_eq!(assets[0].description, "Rust MCP server");

    let valid_profile = Profile::load(&ws, "rust-only").unwrap();
    assert!(valid_profile.unknown_entries(&ws).is_empty());

    let missing_profile = Profile::load(&ws, "missing").unwrap();
    let unknowns = missing_profile.unknown_entries(&ws);
    assert_eq!(unknowns.len(), 1);
    assert!(unknowns[0].contains("ghost-server"));
}

#[test]
fn index_table_save_preserves_unrelated_invalid_status_cells() {
    let md = "# Index\n\n| Type | Name | Path | What it's for | Harnesses | Status |\n\
              | --- | --- | --- | --- | --- | --- |\n\
              | skill | alpha | skills/alpha | Use when testing alpha. | claude | active |\n\
              | skill | beta | skills/beta | Use when testing beta. | codex | depricated |\n";
    let mut table = IndexTable::parse(md);
    assert_eq!(
        table.invalid_statuses(),
        &[("skills/beta".to_string(), "depricated".to_string())]
    );

    assert!(
        table
            .set_status("skills/alpha", Status::Deprecated)
            .expect("set_status on row A should succeed")
    );
    let rendered = table.render();
    assert!(rendered.contains("deprecated"));
    assert!(rendered.contains("depricated"));

    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(dir.path().to_path_buf()).unwrap();
    table.save(&ws).expect("save should succeed");

    let saved = fs::read_to_string(ws.confine("INDEX.md").unwrap()).unwrap();
    let beta_line = saved
        .lines()
        .find(|line| line.contains("skills/beta"))
        .expect("row B should exist");
    assert!(
        beta_line.contains("depricated"),
        "expected invalid status typo on row B to be preserved verbatim, got: {beta_line}"
    );
    let alpha_line = saved
        .lines()
        .find(|line| line.contains("skills/alpha"))
        .expect("row A should exist");
    assert!(alpha_line.contains("deprecated"));

    let reloaded = IndexTable::load(&ws).unwrap();
    assert_eq!(
        reloaded.invalid_statuses(),
        &[("skills/beta".to_string(), "depricated".to_string())]
    );

    assert!(table.set_status("skills/beta", Status::Active).unwrap());
    assert!(table.invalid_statuses().is_empty());
    assert!(!table.render().contains("depricated"));
}

#[test]
fn workspace_rel_strips_nonexistent_and_windows_case_mismatched_paths() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(dir.path().to_path_buf()).unwrap();

    let dotted = ws.root().join("skills/a/../missing-skill/SKILL.md");
    assert_eq!(ws.rel(&dotted), "skills/missing-skill/SKILL.md");

    #[cfg(windows)]
    {
        let toggle_ascii = |s: &str| -> String {
            s.chars()
                .map(|c| {
                    if c.is_ascii_lowercase() {
                        c.to_ascii_uppercase()
                    } else if c.is_ascii_uppercase() {
                        c.to_ascii_lowercase()
                    } else {
                        c
                    }
                })
                .collect()
        };

        let toggled_root = toggle_ascii(&ws.root().to_string_lossy());
        let forward_slash_case_mismatch = PathBuf::from(format!(
            "{}/skills/dangling-target/SKILL.md",
            toggled_root.replace('\\', "/")
        ));
        assert_eq!(
            ws.rel(&forward_slash_case_mismatch),
            "skills/dangling-target/SKILL.md"
        );

        let verbatim_case_mismatch =
            PathBuf::from(format!(r"\\?\{toggled_root}\skills\sub\..\dangling-target"));
        assert_eq!(ws.rel(&verbatim_case_mismatch), "skills/dangling-target");

        let ws_toggled = Workspace::open(PathBuf::from(&toggled_root)).unwrap();
        let canon_nonexistent = ws_toggled
            .canonical_root()
            .join("skills")
            .join("dangling-target");
        let rel = ws_toggled.rel(&canon_nonexistent);
        assert_eq!(rel, "skills/dangling-target");
        assert!(!rel.contains(':'));
    }
}

#[test]
fn profile_save_validates_names_and_roundtrips_json() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(dir.path().to_path_buf()).unwrap();

    let profile = Profile {
        description: Some("Build workflow skills".to_string()),
        skills: vec!["code-review".to_string(), "simplify".to_string()],
        agents: vec!["asset-auditor".to_string()],
        mcp: vec![],
    };

    assert!(profile.save(&ws, "").is_err());
    assert!(profile.save(&ws, "../escape").is_err());
    assert!(profile.save(&ws, ".hidden").is_err());
    assert!(profile.save(&ws, "nested/name").is_err());

    let saved_path = profile
        .save(&ws, "build")
        .expect("Profile::save should succeed");
    assert_eq!(saved_path, ws.confine("profiles/build.json").unwrap());
    assert!(saved_path.is_file());

    let loaded = Profile::load(&ws, "build").expect("saved profile should load");
    assert_eq!(loaded, profile);

    let updated = Profile {
        skills: vec!["code-review".to_string()],
        ..loaded
    };
    updated
        .save(&ws, "build")
        .expect("overwriting existing profile should succeed");
    assert_eq!(Profile::load(&ws, "build").unwrap(), updated);
}

#[test]
fn confine_canonicalizes_ancestor_for_dangling_links_through_aliased_root() {
    let tmp = tempfile::tempdir().unwrap();
    let real_parent = tmp.path().join("real-parent");
    let ws_dir = real_parent.join("ws");
    fs::create_dir_all(ws_dir.join("hooks")).unwrap();

    // Alias parent mimics macOS `/var -> /private/var` and Windows CI `RUNNER~1 -> runneradmin`.
    let alias_parent = tmp.path().join("alias-parent");
    assert!(link_dir_for_test(&real_parent, &alias_parent));

    let ws = Workspace::open(alias_parent.join("ws")).unwrap();

    // 1. Dangling link pointing inside workspace through the uncanonicalized alias path stays confined.
    let inside_target = alias_parent.join("ws").join("inside-gone");
    fs::create_dir_all(&inside_target).unwrap();
    let inside_link = ws_dir.join("hooks/pre-commit");
    assert!(link_dir_for_test(&inside_target, &inside_link));
    fs::remove_dir(&inside_target).unwrap();
    assert!(
        ws.confine("hooks/pre-commit").is_ok(),
        "dangling link targeting an internal path via an aliased parent should stay confined"
    );

    // 2. Dangling link pointing outside workspace through the aliased parent must still be rejected.
    let outside_target = alias_parent.join("outside-gone");
    fs::create_dir_all(&outside_target).unwrap();
    let outside_link = ws_dir.join("hooks/escape");
    assert!(link_dir_for_test(&outside_target, &outside_link));
    fs::remove_dir(&outside_target).unwrap();
    assert!(
        ws.confine("hooks/escape").is_err(),
        "dangling link targeting outside workspace via an aliased parent must be rejected"
    );
}
