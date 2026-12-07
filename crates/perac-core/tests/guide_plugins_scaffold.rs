use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use perac_core::checks;
use perac_core::guide::{self, ActionPriority, GuideOptions, GuidedActionKind};
use perac_core::harness::HarnessKind;
use perac_core::plugins;
use perac_core::provider::{
    GenerateRequest, LlmProvider, OpenAiCompatProvider, ProviderKind, create_provider,
};
use perac_core::route;
use perac_core::scaffold::{self, ScaffoldOptions};
use perac_core::sync::{self, SyncOptions};
use perac_core::{AssetType, Catalog, IndexTable, Workspace};

fn read_http_request(stream: &mut std::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    let mut header_end = None;

    while let Ok(n) = stream.read(&mut chunk) {
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if header_end.is_none()
            && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
        {
            header_end = Some(pos + 4);
        }
        if let Some(end) = header_end {
            let headers = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
            let content_len = headers
                .lines()
                .find_map(|line| {
                    line.strip_prefix("content-length:")
                        .and_then(|v| v.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            if buf.len() >= end + content_len {
                break;
            }
        }
    }

    String::from_utf8_lossy(&buf).into_owned()
}

fn spawn_mock_http_server(
    status_line: &str,
    body: &str,
) -> (String, Arc<Mutex<Vec<String>>>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");
    let status = status_line.to_string();
    let payload = body.to_string();
    let seen_requests = Arc::new(Mutex::new(Vec::new()));
    let seen_clone = Arc::clone(&seen_requests);

    let handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let req = read_http_request(&mut stream);
            seen_clone.lock().expect("mutex poisoned").push(req);
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });

    (format!("http://{addr}"), seen_requests, handle)
}

fn link_dir_for_test(target: &Path, link: &Path) -> bool {
    if let Some(parent) = link.parent() {
        let _ = fs::create_dir_all(parent);
    }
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

fn make_harness_bases(root: &Path) -> BTreeMap<HarnessKind, PathBuf> {
    let mut map = BTreeMap::new();
    for kind in HarnessKind::ALL {
        map.insert(kind, root.join(kind.as_str()));
    }
    map
}

fn make_usage_roots(root: &Path) -> BTreeMap<HarnessKind, PathBuf> {
    let mut map = BTreeMap::new();
    for kind in HarnessKind::ALL {
        map.insert(kind, root.join(kind.as_str()));
    }
    map
}

fn write_skill_fixture(root: &Path, name: &str, description: &str, eval_waiver: bool) {
    fs::create_dir_all(root.join("skills").join(name)).unwrap();
    let waiver = if eval_waiver { "evals: none\n" } else { "" };
    fs::write(
        root.join("skills").join(name).join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {description}\n{waiver}---\n\n# {name}\n\n{description}\n"),
    )
    .unwrap();
}

fn write_agent_fixture(root: &Path, name: &str, description: &str, eval_waiver: bool) {
    fs::create_dir_all(root.join("agents")).unwrap();
    let waiver = if eval_waiver { "evals: none\n" } else { "" };
    fs::write(
        root.join("agents").join(format!("{name}.md")),
        format!("---\nname: {name}\ndescription: {description}\n{waiver}---\n\n# Role\n\n{description}\n"),
    )
    .unwrap();
}

#[test]
fn openai_compat_provider_parses_models_chat_and_error_codes() {
    // 1. /v1/models with Bearer token returns sorted model IDs
    let (models_url, seen_models_reqs, models_handle) = spawn_mock_http_server(
        "200 OK",
        r#"{"object":"list","data":[{"id":"qwen2.5-coder:7b"},{"id":"llama-3.2:3b"}]}"#,
    );
    let provider = OpenAiCompatProvider::new(
        Some(format!("{models_url}/v1/")),
        Some("secret-test-key".to_string()),
    );
    assert_eq!(provider.name(), "openai-compat");
    assert_eq!(provider.base_url(), format!("{models_url}/v1"));
    let models = provider.list_models().expect("list_models should succeed");
    models_handle.join().unwrap();
    assert_eq!(models, vec!["llama-3.2:3b", "qwen2.5-coder:7b"]);
    let raw_models_req = &seen_models_reqs.lock().unwrap()[0];
    assert!(raw_models_req.starts_with("GET /v1/models "));
    assert!(
        raw_models_req
            .to_ascii_lowercase()
            .contains("authorization: bearer secret-test-key")
    );

    // 2. /v1/chat/completions with system + json_mode
    let (chat_url, seen_chat_reqs, chat_handle) = spawn_mock_http_server(
        "200 OK",
        r#"{"id":"chatcmpl-1","choices":[{"index":0,"message":{"role":"assistant","content":"{\"verdict\":\"keep\"}"}}]}"#,
    );
    let chat_provider = create_provider(
        ProviderKind::OpenAiCompat,
        Some(format!("{chat_url}/v1")),
        Some("secret-test-key".to_string()),
    );
    assert_eq!(chat_provider.name(), "openai-compat");
    let reply = chat_provider
        .generate(&GenerateRequest {
            model: "qwen2.5-coder:7b".to_string(),
            system: Some("You are concise.".to_string()),
            prompt: "Return JSON".to_string(),
            json_mode: true,
            timeout_secs: 15,
        })
        .expect("chat completions should succeed");
    chat_handle.join().unwrap();
    assert_eq!(reply, r#"{"verdict":"keep"}"#);

    let raw_chat_req = &seen_chat_reqs.lock().unwrap()[0];
    assert!(raw_chat_req.starts_with("POST /v1/chat/completions "));
    let body_start = raw_chat_req.find("\r\n\r\n").unwrap() + 4;
    let body_val: serde_json::Value = serde_json::from_str(&raw_chat_req[body_start..]).unwrap();
    assert_eq!(body_val["model"], "qwen2.5-coder:7b");
    assert_eq!(body_val["response_format"]["type"], "json_object");
    assert_eq!(body_val["messages"][0]["role"], "system");
    assert_eq!(body_val["messages"][0]["content"], "You are concise.");
    assert_eq!(body_val["messages"][1]["role"], "user");
    assert_eq!(body_val["messages"][1]["content"], "Return JSON");

    // 3. 401 auth hint (and never leaks api_key!)
    let (auth_url, _, auth_handle) = spawn_mock_http_server(
        "401 Unauthorized",
        r#"{"error":{"message":"Incorrect API key provided"}}"#,
    );
    let auth_provider = OpenAiCompatProvider::new(
        Some(format!("{auth_url}/v1")),
        Some("secret-test-key".to_string()),
    );
    let auth_err = auth_provider
        .generate(&GenerateRequest {
            model: "gpt-4o-mini".to_string(),
            system: None,
            prompt: "hello".to_string(),
            json_mode: false,
            timeout_secs: 5,
        })
        .expect_err("401 must return error");
    auth_handle.join().unwrap();
    let auth_msg = auth_err.to_string();
    assert!(auth_msg.contains("PERAC_API_KEY"));
    assert!(auth_msg.contains("401"));
    assert!(!auth_msg.contains("secret-test-key"));

    // 4. 404 model not found hint
    let (not_found_url, _, nf_handle) = spawn_mock_http_server(
        "404 Not Found",
        r#"{"error":{"message":"The model `missing-model` does not exist"}}"#,
    );
    let nf_provider = OpenAiCompatProvider::new(Some(format!("{not_found_url}/v1")), None);
    let nf_err = nf_provider
        .generate(&GenerateRequest {
            model: "missing-model".to_string(),
            system: None,
            prompt: "hello".to_string(),
            json_mode: false,
            timeout_secs: 5,
        })
        .expect_err("404 must return error");
    nf_handle.join().unwrap();
    let nf_msg = nf_err.to_string();
    assert!(nf_msg.contains("missing-model"));
    assert!(nf_msg.to_ascii_lowercase().contains("not found"));

    // 5. Connection refused actionable error
    let unreachable = OpenAiCompatProvider::new(Some("http://127.0.0.1:1/v1".to_string()), None);
    let conn_err = unreachable
        .list_models()
        .expect_err("unreachable endpoint must error");
    assert!(conn_err.to_string().contains("127.0.0.1:1"));
}

#[test]
fn scaffold_create_asset_passes_checks_with_and_without_eval() {
    let dir = tempfile::tempdir().unwrap();
    let ws = perac_core::starter::init_workspace(dir.path(), false).unwrap();

    // 1. Skill with_eval: true
    let skill_eval = scaffold::create_asset(
        &ws,
        &ScaffoldOptions {
            asset_type: AssetType::Skill,
            name: "schema-migration".to_string(),
            description: "Use when writing zero-downtime database schema migrations — verify backward compatibility first.".to_string(),
            harnesses: vec!["claude".to_string(), "codex".to_string()],
            with_eval: true,
        },
    )
    .expect("scaffold skill with eval should succeed");

    assert_eq!(skill_eval.path, "skills/schema-migration");
    assert_eq!(skill_eval.entry_file, "skills/schema-migration/SKILL.md");
    assert_eq!(
        skill_eval.eval_task.as_deref(),
        Some("evals/tasks/schema-migration.md")
    );
    assert_eq!(
        skill_eval.route_file.as_deref(),
        Some("evals/routes/custom.md")
    );
    assert!(skill_eval.index_updated);

    let skill_md = fs::read_to_string(ws.confine(&skill_eval.entry_file).unwrap()).unwrap();
    assert!(!skill_md.contains("evals: none"));
    assert!(skill_md.contains("## When to use"));
    assert!(skill_md.contains("## Process"));
    assert!(skill_md.contains("## Output"));

    // 2. Skill with_eval: false (waiver included, no eval task)
    let skill_no_eval = scaffold::create_asset(
        &ws,
        &ScaffoldOptions {
            asset_type: AssetType::Skill,
            name: "quick-lint".to_string(),
            description: "Use when running quick formatting checks before commit.".to_string(),
            harnesses: vec![],
            with_eval: false,
        },
    )
    .expect("scaffold skill without eval should succeed");
    assert!(skill_no_eval.eval_task.is_none());
    assert!(skill_no_eval.route_file.is_none());
    let quick_md = fs::read_to_string(ws.confine(&skill_no_eval.entry_file).unwrap()).unwrap();
    assert!(quick_md.contains("evals: none"));

    // 3. Agent with_eval: true and with_eval: false
    let agent_eval = scaffold::create_asset(
        &ws,
        &ScaffoldOptions {
            asset_type: AssetType::Agent,
            name: "perf-reviewer".to_string(),
            description: "Use when auditing database query regressions across changed endpoints."
                .to_string(),
            harnesses: vec!["claude".to_string()],
            with_eval: true,
        },
    )
    .expect("scaffold agent with eval should succeed");
    assert_eq!(agent_eval.path, "agents/perf-reviewer.md");
    assert_eq!(
        agent_eval.eval_task.as_deref(),
        Some("evals/tasks/perf-reviewer.md")
    );
    let task_md = fs::read_to_string(
        ws.confine(agent_eval.eval_task.as_deref().unwrap())
            .unwrap(),
    )
    .unwrap();
    assert!(task_md.contains("asset: agents/perf-reviewer"));

    let agent_no_eval = scaffold::create_asset(
        &ws,
        &ScaffoldOptions {
            asset_type: AssetType::Agent,
            name: "notes-helper".to_string(),
            description: "Use when summarizing changelog entries for internal notes.".to_string(),
            harnesses: vec![],
            with_eval: false,
        },
    )
    .expect("scaffold agent without eval should succeed");
    assert!(agent_no_eval.eval_task.is_none());

    // 4. Plugin bundle
    let plugin_res = scaffold::create_asset(
        &ws,
        &ScaffoldOptions {
            asset_type: AssetType::Plugin,
            name: "db-toolkit".to_string(),
            description: "Database migration and query audit bundle.".to_string(),
            harnesses: vec!["claude".to_string(), "cursor".to_string()],
            with_eval: true,
        },
    )
    .expect("scaffold plugin should succeed");
    assert_eq!(plugin_res.path, "plugins/db-toolkit");
    assert_eq!(plugin_res.entry_file, "plugins/db-toolkit/plugin.json");
    assert!(plugin_res.eval_task.is_none());
    assert!(
        ws.confine("plugins/db-toolkit/README.md")
            .unwrap()
            .is_file()
    );
    let bundle = plugins::get(&ws, "db-toolkit").unwrap();
    assert!(bundle.valid);
    assert_eq!(bundle.version, "0.1.0");
    assert_eq!(bundle.harnesses, vec!["claude", "cursor"]);

    // Full workspace check & route suite must pass immediately!
    let check_report = checks::run(&ws);
    assert!(
        check_report.ok,
        "scaffolded workspace failed checks: {:?}",
        check_report.problems
    );
    assert!(
        check_report.warnings.is_empty(),
        "warnings: {:?}",
        check_report.warnings
    );

    let suite = route::load_cases(&ws);
    assert!(
        suite.problems.is_empty(),
        "route problems: {:?}",
        suite.problems
    );
    assert_eq!(suite.cases.len(), 2);
    let lexical = route::run_lexical(&ws, &suite);
    assert_eq!(lexical.accuracy, 1.0);

    // 5. Validation rejections
    let mcp_err = scaffold::create_asset(
        &ws,
        &ScaffoldOptions {
            asset_type: AssetType::Mcp,
            name: "my-mcp".to_string(),
            description: "Standalone MCP server".to_string(),
            harnesses: vec![],
            with_eval: false,
        },
    )
    .expect_err("MCP scaffolding must return clear guidance error");
    assert!(mcp_err.to_string().contains("Rust binary") || mcp_err.to_string().contains("mcp/"));

    assert!(
        scaffold::create_asset(
            &ws,
            &ScaffoldOptions {
                asset_type: AssetType::Skill,
                name: "BadName".to_string(),
                description: "Use when testing bad names.".to_string(),
                harnesses: vec![],
                with_eval: false,
            },
        )
        .is_err()
    );
    assert!(
        scaffold::create_asset(
            &ws,
            &ScaffoldOptions {
                asset_type: AssetType::Skill,
                name: "missing-prefix".to_string(),
                description: "Does not start with trigger phrase.".to_string(),
                harnesses: vec![],
                with_eval: false,
            },
        )
        .is_err()
    );
    assert!(
        scaffold::create_asset(
            &ws,
            &ScaffoldOptions {
                asset_type: AssetType::Skill,
                name: "bad-harness".to_string(),
                description: "Use when testing harness validation.".to_string(),
                harnesses: vec!["bogus".to_string()],
                with_eval: false,
            },
        )
        .is_err()
    );
    assert!(
        scaffold::create_asset(
            &ws,
            &ScaffoldOptions {
                asset_type: AssetType::Skill,
                name: "schema-migration".to_string(),
                description: "Use when duplicating an existing skill.".to_string(),
                harnesses: vec![],
                with_eval: false,
            },
        )
        .is_err()
    );
}

#[test]
fn plugins_list_resolve_sync_and_install_with_cycle_and_rollback_safety() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    write_skill_fixture(root, "alpha", "Use when running alpha workflow.", true);
    write_skill_fixture(root, "beta", "Use when running beta workflow.", true);
    write_skill_fixture(root, "unused", "Use when running unused workflow.", true);
    write_agent_fixture(root, "auditor", "Use when auditing bundle assets.", true);
    fs::create_dir_all(root.join("mcp/notes")).unwrap();
    fs::write(
        root.join("mcp/notes/Cargo.toml"),
        "[package]\nname = \"notes\"\nversion = \"0.1.0\"\ndescription = \"Notes MCP\"\n",
    )
    .unwrap();
    fs::write(root.join("mcp/notes/README.md"), "# Notes\n").unwrap();

    fs::create_dir_all(root.join("plugins/valid-pack")).unwrap();
    fs::write(
        root.join("plugins/valid-pack/plugin.json"),
        r#"{
  "name": "valid-pack",
  "version": "1.2.0",
  "description": "Valid bundle using canonical paths.",
  "harnesses": ["claude", "codex"],
  "skills": ["skills/alpha"],
  "agents": ["agents/auditor.md"],
  "mcp": ["mcp/notes"]
}"#,
    )
    .unwrap();

    fs::create_dir_all(root.join("plugins/bare-pack")).unwrap();
    fs::write(
        root.join("plugins/bare-pack/plugin.json"),
        r#"{
  "name": "bare-pack",
  "version": "0.5.0",
  "description": "Bundle using bare asset names.",
  "harnesses": ["claude"],
  "skills": ["beta"],
  "agents": ["auditor"],
  "mcp": ["notes"]
}"#,
    )
    .unwrap();

    fs::create_dir_all(root.join("plugins/broken-pack")).unwrap();
    fs::write(
        root.join("plugins/broken-pack/plugin.json"),
        r#"{
  "name": "broken-pack",
  "version": "0.1.0",
  "description": "Broken bundle",
  "skills": ["skills/missing-skill", "../outside"],
  "agents": [],
  "mcp": []
}"#,
    )
    .unwrap();

    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | alpha | skills/alpha | Use when running alpha workflow. | — | active |\n\
         | skill | beta | skills/beta | Use when running beta workflow. | — | active |\n\
         | skill | unused | skills/unused | Use when running unused workflow. | — | active |\n\
         | agent | auditor | agents/auditor.md | Use when auditing bundle assets. | — | active |\n\
         | mcp | notes | mcp/notes | Notes MCP | — | active |\n\
         | plugin | valid-pack | plugins/valid-pack | Valid bundle using canonical paths. | claude, codex | active |\n\
         | plugin | bare-pack | plugins/bare-pack | Bundle using bare asset names. | claude | active |\n\
         | plugin | broken-pack | plugins/broken-pack | Broken bundle | — | active |\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();

    let bundles = plugins::list(&ws);
    let names: Vec<&str> = bundles.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, vec!["bare-pack", "broken-pack", "valid-pack"]);
    assert!(bundles[0].valid);
    assert!(!bundles[1].valid);
    assert_eq!(
        bundles[1].missing_entries,
        vec!["skills/missing-skill", "../outside"]
    );
    assert!(bundles[2].valid);

    let (s1, a1, m1) = plugins::resolve_asset_selection(&ws, "valid-pack").unwrap();
    assert_eq!(s1, vec!["alpha"]);
    assert_eq!(a1, vec!["auditor"]);
    assert_eq!(m1, vec!["notes"]);

    let (s2, a2, m2) = plugins::resolve_asset_selection(&ws, "bare-pack").unwrap();
    assert_eq!(s2, vec!["beta"]);
    assert_eq!(a2, vec!["auditor"]);
    assert_eq!(m2, vec!["notes"]);

    assert!(plugins::resolve_asset_selection(&ws, "broken-pack").is_err());

    // Sync with plugin selection + reject profile & plugin together
    let harness_root = tempfile::tempdir().unwrap();
    let bases = make_harness_bases(harness_root.path());

    assert!(
        sync::plan_and_apply(
            &ws,
            &SyncOptions {
                targets: vec![HarnessKind::Claude],
                base_overrides: bases.clone(),
                profile: Some("all".to_string()),
                plugin: Some("valid-pack".to_string()),
                ..Default::default()
            },
        )
        .is_err()
    );

    let sync_rep = sync::plan_and_apply(
        &ws,
        &SyncOptions {
            targets: vec![HarnessKind::Claude, HarnessKind::Cursor],
            base_overrides: bases.clone(),
            plugin: Some("valid-pack".to_string()),
            apply: true,
            ..Default::default()
        },
    )
    .expect("sync with plugin should succeed");
    assert!(sync_rep.apply);
    assert!(bases[&HarnessKind::Claude].join("skills/alpha").exists());
    assert!(
        bases[&HarnessKind::Claude]
            .join("agents/auditor.md")
            .exists()
    );
    assert!(!bases[&HarnessKind::Claude].join("skills/beta").exists());
    assert!(!bases[&HarnessKind::Claude].join("skills/unused").exists());
    assert!(
        bases[&HarnessKind::Cursor]
            .join("rules/alpha.mdc")
            .is_file()
    );
    assert!(
        bases[&HarnessKind::Cursor]
            .join("rules/agent-auditor.mdc")
            .is_file()
    );

    // install_from_dir: valid bundle + name_override
    let ext_tmp = tempfile::tempdir().unwrap();
    let valid_src = ext_tmp.path().join("src-pack");
    fs::create_dir_all(valid_src.join("docs")).unwrap();
    fs::write(
        valid_src.join("plugin.json"),
        r#"{"name":"ext-pack","version":"0.2.0","description":"External pack","harnesses":["claude"],"skills":["skills/alpha"],"agents":[],"mcp":[]}"#,
    )
    .unwrap();
    fs::write(valid_src.join("docs/guide.md"), "# Guide\n").unwrap();

    let installed = plugins::install_from_dir(&ws, &valid_src, None).unwrap();
    assert_eq!(installed.name, "ext-pack");
    assert!(installed.valid);
    assert!(
        ws.confine("plugins/ext-pack/docs/guide.md")
            .unwrap()
            .is_file()
    );
    assert!(index_table_has_path(&ws, "plugins/ext-pack"));

    let renamed = plugins::install_from_dir(&ws, &valid_src, Some("renamed-pack")).unwrap();
    assert_eq!(renamed.name, "renamed-pack");
    assert!(renamed.valid);
    let renamed_json: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(ws.confine("plugins/renamed-pack/plugin.json").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(renamed_json["name"], "renamed-pack");

    // install_from_dir: cyclic symlink rejection (must not leave dest directory)
    let cycle_src = ext_tmp.path().join("cycle-pack");
    fs::create_dir_all(cycle_src.join("sub")).unwrap();
    fs::write(
        cycle_src.join("plugin.json"),
        r#"{"name":"cycle-pack","version":"0.1.0","description":"Cycle test"}"#,
    )
    .unwrap();
    assert!(
        link_dir_for_test(&cycle_src, &cycle_src.join("sub/loop")),
        "test requires symlink or Windows junction support"
    );
    let cycle_err = plugins::install_from_dir(&ws, &cycle_src, None)
        .expect_err("cyclic symlink in source must be rejected");
    assert!(
        cycle_err
            .to_string()
            .to_ascii_lowercase()
            .contains("cyclic")
    );
    assert!(!root.join("plugins/cycle-pack").exists());

    // install_from_dir: escaping symlink rejection
    let outside_secret = ext_tmp.path().join("outside-secret");
    fs::create_dir_all(&outside_secret).unwrap();
    fs::write(outside_secret.join("secret.txt"), "top-secret").unwrap();
    let escape_src = ext_tmp.path().join("escape-pack");
    fs::create_dir_all(&escape_src).unwrap();
    fs::write(
        escape_src.join("plugin.json"),
        r#"{"name":"escape-pack","version":"0.1.0","description":"Escape test"}"#,
    )
    .unwrap();
    assert!(link_dir_for_test(&outside_secret, &escape_src.join("leak")));
    assert!(plugins::install_from_dir(&ws, &escape_src, None).is_err());
    assert!(!root.join("plugins/escape-pack").exists());

    // install_from_dir: rollback cleanup when INDEX.md save/load fails
    let rb_ws_dir = ext_tmp.path().join("rollback-ws");
    fs::create_dir_all(rb_ws_dir.join("INDEX.md")).unwrap(); // INDEX.md is a directory -> fails load!
    let rb_ws = Workspace::open(rb_ws_dir.clone()).unwrap();
    assert!(plugins::install_from_dir(&rb_ws, &valid_src, Some("rollback-pack")).is_err());
    assert!(
        !rb_ws_dir.join("plugins/rollback-pack").exists(),
        "failed install must clean up plugins/rollback-pack"
    );
}

fn index_table_has_path(ws: &Workspace, path: &str) -> bool {
    IndexTable::load(ws)
        .map(|t| t.has_path(path))
        .unwrap_or(false)
}

#[test]
fn guide_diagnose_scores_healthy_vs_broken_workspace_and_emits_prioritized_actions() {
    let tmp = tempfile::tempdir().unwrap();

    // 1. Healthy workspace
    let healthy_root = tmp.path().join("healthy");
    let healthy_ws = perac_core::starter::init_workspace(&healthy_root, false).unwrap();
    scaffold::create_asset(
        &healthy_ws,
        &ScaffoldOptions {
            asset_type: AssetType::Skill,
            name: "api-design".to_string(),
            description: "Use when designing REST API contracts and payload schemas.".to_string(),
            harnesses: vec![],
            with_eval: true,
        },
    )
    .unwrap();
    fs::create_dir_all(healthy_root.join("evals/results")).unwrap();
    fs::write(
        healthy_root.join("evals/results/api-design-2026-12-07.md"),
        "---\ntask: api-design\nasset: skills/api-design\nrecorded: 2026-12-07\nmodel: qwen2.5:7b\nharness: ollama\nverdict: keep\n---\n\n# Result\n",
    )
    .unwrap();

    let healthy_bases = make_harness_bases(&tmp.path().join("healthy-harnesses"));
    sync::plan_and_apply(
        &healthy_ws,
        &SyncOptions {
            targets: HarnessKind::ALL.to_vec(),
            base_overrides: healthy_bases.clone(),
            mcp_servers: vec![perac_core::harness::McpServerSpec {
                name: "perac".to_string(),
                command: "perac".to_string(),
                args: vec!["mcp".to_string()],
                env: BTreeMap::new(),
            }],
            apply: true,
            ..Default::default()
        },
    )
    .unwrap();

    let healthy_logs_root = tmp.path().join("healthy-logs");
    let healthy_usage_roots = make_usage_roots(&healthy_logs_root);
    fs::create_dir_all(&healthy_usage_roots[&HarnessKind::Claude]).unwrap();
    fs::write(
        healthy_usage_roots[&HarnessKind::Claude].join("session.jsonl"),
        "{\"timestamp\":\"2026-12-07T10:00:00Z\",\"type\":\"tool_use\",\"input\":{\"skill\":\"api-design\"}}\n",
    )
    .unwrap();

    let healthy_report = guide::diagnose(
        &healthy_ws,
        &GuideOptions {
            base_overrides: healthy_bases.clone(),
            usage_roots: healthy_usage_roots,
            budget_limit: None,
            stale_days: 30,
            include_usage: true,
        },
    )
    .unwrap();

    assert_eq!(healthy_report.pillars.len(), 6);
    let pillar_sum: u8 = healthy_report.pillars.iter().map(|p| p.score).sum();
    assert_eq!(healthy_report.health_score, pillar_sum);
    assert_eq!(
        healthy_report
            .pillars
            .iter()
            .map(|p| p.max_score)
            .sum::<u8>(),
        100
    );
    assert_eq!(healthy_report.trust_score, 100);
    assert_eq!(healthy_report.audit_findings, 0);
    assert!(
        healthy_report.health_score >= 90,
        "expected healthy workspace >= 90, got {} ({:?})",
        healthy_report.health_score,
        healthy_report.pillars
    );
    assert_eq!(healthy_report.grade, "A");
    assert_eq!(healthy_report.routing_accuracy, Some(1.0));
    assert_eq!(healthy_report.active_assets, 1);

    // Without usage scanning, Utilization must report full 10 with "transcripts not scanned"
    let no_usage_report = guide::diagnose(
        &healthy_ws,
        &GuideOptions {
            base_overrides: healthy_bases,
            include_usage: false,
            ..Default::default()
        },
    )
    .unwrap();
    let util = no_usage_report
        .pillars
        .iter()
        .find(|p| p.pillar == "Utilization")
        .unwrap();
    assert_eq!(util.score, 10);
    assert_eq!(util.max_score, 10);
    assert_eq!(util.summary, "transcripts not scanned");

    // 2. Broken workspace (check failures, dangling harness link, collision, uncovered eval, unused asset)
    let broken_root = tmp.path().join("broken");
    fs::create_dir_all(broken_root.join("skills/dup-a")).unwrap();
    fs::create_dir_all(broken_root.join("skills/dup-b")).unwrap();
    fs::create_dir_all(broken_root.join("skills/uncovered")).unwrap();
    fs::create_dir_all(broken_root.join("evals/routes")).unwrap();

    fs::write(
        broken_root.join("skills/dup-a/SKILL.md"),
        "---\nname: dup-a\ndescription: Use when reviewing API handlers for security flaws.\nevals: none\n---\n",
    )
    .unwrap();
    fs::write(
        broken_root.join("skills/dup-b/SKILL.md"),
        "---\nname: dup-b\ndescription: Use when reviewing API handlers for security bugs.\nevals: none\n---\n",
    )
    .unwrap();
    fs::write(
        broken_root.join("skills/uncovered/SKILL.md"),
        "---\nname: uncovered\ndescription: Missing trigger prefix and missing eval.\n---\n",
    )
    .unwrap();
    // Missing `skills/uncovered` from INDEX.md + description mismatch
    fs::write(
        broken_root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | dup-a | skills/dup-a | Use when reviewing API handlers for security flaws. | — | active |\n\
         | skill | dup-b | skills/dup-b | Use when reviewing API handlers for security bugs. | — | active |\n",
    )
    .unwrap();
    fs::write(
        broken_root.join("evals/routes/bad.md"),
        "- Review API handlers for security bugs -> skills/dup-a\n",
    )
    .unwrap();

    let broken_ws = Workspace::open(broken_root.clone()).unwrap();
    let broken_bases = make_harness_bases(&tmp.path().join("broken-harnesses"));
    // Create dangling link inside Claude base
    let gone = tmp.path().join("gone-dir");
    fs::create_dir_all(&gone).unwrap();
    assert!(link_dir_for_test(
        &gone,
        &broken_bases[&HarnessKind::Claude].join("skills/dup-a")
    ));
    fs::remove_dir(&gone).unwrap();

    let broken_logs_root = tmp.path().join("broken-logs");
    let broken_usage_roots = make_usage_roots(&broken_logs_root);
    fs::create_dir_all(&broken_usage_roots[&HarnessKind::Claude]).unwrap();
    fs::write(
        broken_usage_roots[&HarnessKind::Claude].join("session.jsonl"),
        "{\"timestamp\":\"2026-12-07T10:00:00Z\",\"type\":\"tool_use\",\"input\":{\"skill\":\"dup-a\"}}\n",
    )
    .unwrap();

    let broken_report = guide::diagnose(
        &broken_ws,
        &GuideOptions {
            base_overrides: broken_bases,
            usage_roots: broken_usage_roots,
            budget_limit: Some(10),
            stale_days: 30,
            include_usage: true,
        },
    )
    .unwrap();

    assert!(broken_report.health_score < healthy_report.health_score);
    assert!(broken_report.health_score < 70);
    assert_ne!(broken_report.grade, "A");
    assert!(!broken_report.actions.is_empty());

    // Actions must be sorted Critical -> High -> Medium -> Low
    for pair in broken_report.actions.windows(2) {
        assert!(pair[0].priority <= pair[1].priority);
    }
    assert_eq!(broken_report.actions[0].priority, ActionPriority::Critical);
    assert!(
        broken_report
            .actions
            .iter()
            .any(|a| a.kind == GuidedActionKind::FixCheck)
    );
    assert!(
        broken_report
            .actions
            .iter()
            .any(|a| a.kind == GuidedActionKind::RepairHarnesses)
    );
    assert!(
        broken_report
            .actions
            .iter()
            .any(|a| a.kind == GuidedActionKind::ResolveCollision)
    );
    assert!(
        broken_report
            .actions
            .iter()
            .any(|a| a.kind == GuidedActionKind::GenerateEvalTask)
    );
    assert!(
        broken_report
            .actions
            .iter()
            .any(|a| a.kind == GuidedActionKind::DeprecateUnused)
    );

    // Non-auto-fixable wiring action (e.g. orphan file with dangling == 0 and undrifted_copies == 0)
    // must emit `perac doctor`, never `perac doctor --fix --apply`.
    let manual_root = tmp.path().join("manual-wiring");
    let manual_ws = perac_core::starter::init_workspace(&manual_root, false).unwrap();
    scaffold::create_asset(
        &manual_ws,
        &ScaffoldOptions {
            asset_type: AssetType::Skill,
            name: "clean-skill".to_string(),
            description: "Use when checking clean wiring.".to_string(),
            harnesses: vec!["claude".to_string()],
            with_eval: false,
        },
    )
    .unwrap();
    let manual_bases = make_harness_bases(&tmp.path().join("manual-harnesses"));
    sync::plan_and_apply(
        &manual_ws,
        &SyncOptions {
            targets: vec![HarnessKind::Claude],
            base_overrides: manual_bases.clone(),
            apply: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(link_dir_for_test(
        &manual_root.join("skills/clean-skill"),
        &manual_bases[&HarnessKind::Claude].join("skills/orphan-link"),
    ));
    let manual_report = guide::diagnose(
        &manual_ws,
        &GuideOptions {
            base_overrides: manual_bases,
            ..Default::default()
        },
    )
    .unwrap();
    let hygiene_action = manual_report
        .actions
        .iter()
        .find(|a| a.id == "repair-harnesses:hygiene")
        .expect("expected repair-harnesses:hygiene action");
    assert!(!hygiene_action.auto_fixable);
    assert_eq!(hygiene_action.cli_command, "perac doctor");
}

#[test]
fn guide_recommend_for_task_returns_confidence_ambiguity_plugins_and_workflow() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    write_skill_fixture(
        root,
        "problem-frame",
        "Use when a request is vague — turn it into a problem statement with scope and goals.",
        true,
    );
    write_skill_fixture(
        root,
        "design-contract",
        "Use when designing API contracts, data schemas, and boundaries before coding.",
        true,
    );
    write_skill_fixture(
        root,
        "implementation-plan",
        "Use when planning a multi-file change into ordered implementation steps.",
        true,
    );
    write_skill_fixture(
        root,
        "debug-reproduce",
        "Use when a test fails or code is broken — reproduce and debug root cause.",
        true,
    );
    write_skill_fixture(
        root,
        "code-review",
        "Use when reviewing a pull request diff for security and correctness issues.",
        true,
    );
    write_skill_fixture(
        root,
        "release-notes",
        "Use when shipping a release — draft changelog notes and upgrade steps.",
        true,
    );
    write_skill_fixture(
        root,
        "api-audit-a",
        "Use when auditing REST endpoints for authentication vulnerabilities.",
        true,
    );
    write_skill_fixture(
        root,
        "api-audit-b",
        "Use when auditing REST endpoints for authorization vulnerabilities.",
        true,
    );
    write_skill_fixture(
        root,
        "retired-review",
        "Use when reviewing a pull request diff and shipping release notes.",
        true,
    );

    fs::create_dir_all(root.join("plugins/delivery-pack")).unwrap();
    fs::write(
        root.join("plugins/delivery-pack/plugin.json"),
        r#"{
  "name": "delivery-pack",
  "version": "0.1.0",
  "description": "End-to-end delivery workflow skills.",
  "harnesses": ["claude"],
  "skills": ["skills/problem-frame", "skills/code-review", "skills/release-notes"],
  "agents": [],
  "mcp": []
}"#,
    )
    .unwrap();

    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | problem-frame | skills/problem-frame | Use when a request is vague — turn it into a problem statement with scope and goals. | — | active |\n\
         | skill | design-contract | skills/design-contract | Use when designing API contracts, data schemas, and boundaries before coding. | — | active |\n\
         | skill | implementation-plan | skills/implementation-plan | Use when planning a multi-file change into ordered implementation steps. | — | active |\n\
         | skill | debug-reproduce | skills/debug-reproduce | Use when a test fails or code is broken — reproduce and debug root cause. | — | active |\n\
         | skill | code-review | skills/code-review | Use when reviewing a pull request diff for security and correctness issues. | — | active |\n\
         | skill | release-notes | skills/release-notes | Use when shipping a release — draft changelog notes and upgrade steps. | — | active |\n\
         | skill | api-audit-a | skills/api-audit-a | Use when auditing REST endpoints for authentication vulnerabilities. | — | active |\n\
         | skill | api-audit-b | skills/api-audit-b | Use when auditing REST endpoints for authorization vulnerabilities. | — | active |\n\
         | skill | retired-review | skills/retired-review | Use when reviewing a pull request diff and shipping release notes. | — | deprecated |\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    assert!(Catalog::exists(&ws, AssetType::Skill, "problem-frame"));

    let multi_phase = guide::recommend_for_task(
        &ws,
        "Frame this vague problem, design the API contract, create an implementation plan, debug failing tests, review the pull request diff for security, and draft release notes.",
        5,
    );
    assert!(!multi_phase.recommendations.is_empty());
    assert!(multi_phase.recommendations.len() <= 5);
    assert!(
        multi_phase
            .recommendations
            .iter()
            .all(|r| r.name != "retired-review")
    );
    for rec in &multi_phase.recommendations {
        assert!(rec.confidence > 0.0 && rec.confidence <= 1.0);
        assert!(!rec.matched_terms.is_empty());
    }
    assert!(
        multi_phase
            .recommended_plugins
            .contains(&"delivery-pack".to_string())
    );
    assert!(
        multi_phase.workflow.len() >= 4,
        "expected multi-phase workflow, got: {:?}",
        multi_phase.workflow
    );
    for (idx, step) in multi_phase.workflow.iter().enumerate() {
        assert_eq!(step.step, idx + 1);
        assert!(
            ws.confine(&step.asset_path).unwrap().exists(),
            "workflow step must point to existing asset: {}",
            step.asset_path
        );
    }

    // Ambiguity warning when top 2 skills overlap closely
    let ambiguous = guide::recommend_for_task(&ws, "audit REST endpoints for vulnerabilities", 4);
    assert!(ambiguous.recommendations.len() >= 2);
    let warn = ambiguous
        .ambiguity_warning
        .as_deref()
        .expect("expected ambiguity warning for overlapping skills");
    assert!(warn.contains("skills/api-audit-a"));
    assert!(warn.contains("skills/api-audit-b"));
    assert!(warn.contains("perac evolve propose"));
}
