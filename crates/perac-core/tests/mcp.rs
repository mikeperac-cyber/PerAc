use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::process::Command;

use perac_core::Workspace;
use perac_core::mcp::{PROTOCOL_VERSION, serve_stdio};
use serde_json::{Value, json};

fn starter_workspace() -> Workspace {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/starter");
    Workspace::open(root).expect("open templates/starter")
}

fn run_session(ws: &Workspace, requests: &[String]) -> Vec<Value> {
    let input = format!("{}\n", requests.join("\n"));
    let reader = Cursor::new(input.into_bytes());
    let mut output = Vec::new();
    serve_stdio(ws, reader, &mut output).expect("serve_stdio should succeed");
    let text = String::from_utf8(output).expect("MCP output should be valid UTF-8");
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            serde_json::from_str::<Value>(line).expect("response line should be valid JSON")
        })
        .collect()
}

#[test]
fn mcp_handshake_lists_nine_readonly_tools_and_enforces_path_confinement() {
    let ws = starter_workspace();
    let requests = vec![
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "test-client", "version": "0.1.0" }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "check_workspace",
                "arguments": {}
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "find_asset",
                "arguments": { "query": "review diff" }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "asset_budget",
                "arguments": { "profile": "build" }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "read_asset",
                "arguments": { "path": "skills/code-review" }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "read_asset",
                "arguments": { "path": "../Cargo.toml" }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": {
                "name": "audit_workspace",
                "arguments": {}
            }
        })
        .to_string(),
    ];

    let responses = run_session(&ws, &requests);
    // `notifications/initialized` must emit no response, so 9 lines -> 8 responses.
    assert_eq!(responses.len(), 8);

    // 1. initialize
    assert_eq!(responses[0]["id"], json!(1));
    assert_eq!(
        responses[0]["result"]["protocolVersion"],
        json!("2025-06-18")
    );
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], json!("perac"));

    // 2. tools/list
    assert_eq!(responses[1]["id"], json!(2));
    let tools = responses[1]["result"]["tools"]
        .as_array()
        .expect("tools should be an array");
    assert_eq!(tools.len(), 9);
    let expected_names = [
        "find_asset",
        "read_asset",
        "asset_budget",
        "asset_changelog",
        "check_workspace",
        "audit_workspace",
        "guide_workspace",
        "recommend_workflow",
        "resolve_skill",
    ];
    for expected in expected_names {
        let tool = tools
            .iter()
            .find(|t| t["name"] == expected)
            .unwrap_or_else(|| panic!("missing tool {expected}"));
        assert!(
            !tool["description"].as_str().unwrap_or("").trim().is_empty(),
            "tool {expected} must have non-empty description"
        );
        assert!(tool["inputSchema"].is_object());
    }

    // 3. check_workspace
    assert_eq!(responses[2]["id"], json!(3));
    assert_ne!(responses[2]["result"]["isError"], json!(true));
    let check_text = responses[2]["result"]["content"][0]["text"]
        .as_str()
        .expect("check_workspace text");
    let check_json: Value = serde_json::from_str(check_text).expect("check_workspace JSON");
    assert_eq!(check_json["ok"], json!(true));

    // 4. find_asset
    assert_eq!(responses[3]["id"], json!(4));
    assert_ne!(responses[3]["result"]["isError"], json!(true));
    let find_text = responses[3]["result"]["content"][0]["text"]
        .as_str()
        .expect("find_asset text");
    let matches: Value = serde_json::from_str(find_text).expect("find_asset JSON");
    let matches_arr = matches.as_array().expect("find_asset returns JSON list");
    assert!(!matches_arr.is_empty());
    assert_eq!(matches_arr[0]["path"], json!("skills/code-review"));
    assert_eq!(matches_arr[0]["type"], json!("skill"));
    assert_eq!(matches_arr[0]["name"], json!("code-review"));
    assert!(matches_arr[0]["score"].as_f64().unwrap_or(0.0) > 0.0);

    // 5. asset_budget
    assert_eq!(responses[4]["id"], json!(5));
    assert_ne!(responses[4]["result"]["isError"], json!(true));
    let budget_text = responses[4]["result"]["content"][0]["text"]
        .as_str()
        .expect("asset_budget text");
    let budget_json: Value = serde_json::from_str(budget_text).expect("asset_budget JSON");
    assert!(budget_json["totalTokens"].as_u64().unwrap_or(0) > 0);
    assert_eq!(budget_json["profile"], json!("build"));
    assert!(budget_json["assets"].is_array());
    assert!(budget_json["collisions"].is_array());

    // 6. read_asset valid skill
    assert_eq!(responses[5]["id"], json!(6));
    assert_ne!(responses[5]["result"]["isError"], json!(true));
    let skill_text = responses[5]["result"]["content"][0]["text"]
        .as_str()
        .expect("read_asset text");
    assert!(skill_text.contains("# Code review"));
    assert!(skill_text.contains("name: code-review"));

    // 7. read_asset traversal rejection
    assert_eq!(responses[6]["id"], json!(7));
    assert_eq!(responses[6]["result"]["isError"], json!(true));
    let err_text = responses[6]["result"]["content"][0]["text"]
        .as_str()
        .expect("read_asset error text");
    assert!(err_text.starts_with("error:"));
    assert!(!err_text.contains("[package]"));
    assert!(!err_text.contains("[workspace]"));

    // 8. audit_workspace on starter
    assert_eq!(responses[7]["id"], json!(8));
    assert_ne!(responses[7]["result"]["isError"], json!(true));
    let audit_text = responses[7]["result"]["content"][0]["text"]
        .as_str()
        .expect("audit_workspace text");
    let audit_json: Value = serde_json::from_str(audit_text).expect("audit_workspace JSON");
    assert!(audit_json["trust_score"].as_u64().unwrap_or(0) >= 90);
    assert_eq!(audit_json["grade"], json!("A"));
    assert!(audit_json["findings"].is_array());
}

#[test]
fn mcp_rejects_flag_injection_in_changelog_and_handles_invalid_json() {
    let ws = starter_workspace();
    let requests = vec![
        json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "asset_changelog",
                "arguments": {
                    "asset": "skills/code-review",
                    "since": "--exec=evil"
                }
            }
        })
        .to_string(),
        "{not valid json".to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "ping"
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": {
                "name": "nonexistent_tool",
                "arguments": {}
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "unknown/method"
        })
        .to_string(),
    ];

    let responses = run_session(&ws, &requests);
    assert_eq!(responses.len(), 5);

    // 1. Flag injection rejected
    assert_eq!(responses[0]["id"], json!(10));
    assert_eq!(responses[0]["result"]["isError"], json!(true));

    // 2. Invalid JSON line -> -32700 Parse Error with id: null
    assert_eq!(responses[1]["id"], Value::Null);
    assert_eq!(responses[1]["error"]["code"], json!(-32700));

    // 3. Subsequent ping succeeds
    assert_eq!(responses[2]["id"], json!(11));
    assert_eq!(responses[2]["result"], json!({}));

    // 4. Unknown tool -> isError: true
    assert_eq!(responses[3]["id"], json!(12));
    assert_eq!(responses[3]["result"]["isError"], json!(true));
    assert!(
        responses[3]["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("unknown tool: nonexistent_tool")
    );

    // 5. Unknown method -> -32601
    assert_eq!(responses[4]["id"], json!(13));
    assert_eq!(responses[4]["error"]["code"], json!(-32601));
}

#[test]
fn mcp_enforces_asset_dir_boundary_unknown_profile_and_git_changelog() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("skills/alpha")).unwrap();
    fs::create_dir_all(root.join("agents")).unwrap();
    fs::create_dir_all(root.join("profiles")).unwrap();
    fs::write(
        root.join("skills/alpha/SKILL.md"),
        "---\nname: alpha\ndescription: Use when testing alpha.\nevals: none\n---\n\nAlpha body.\n",
    )
    .unwrap();
    fs::write(
        root.join("agents/helper.md"),
        "---\nname: helper\ndescription: Use when testing helper agent.\nevals: none\n---\n\nHelper body.\n",
    )
    .unwrap();
    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n| --- | --- | --- | --- | --- | --- |\n| skill | alpha | skills/alpha | Use when testing alpha. | — | active |\n| agent | helper | agents/helper.md | Use when testing helper agent. | — | active |\n",
    )
    .unwrap();
    fs::write(
        root.join("profiles/core.json"),
        r#"{"description":"Core","skills":["alpha"],"agents":["helper"],"mcp":[]}"#,
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();

    let requests = vec![
        // Cannot read INDEX.md (outside skills/agents/mcp/plugins)
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "read_asset", "arguments": { "path": "INDEX.md" } }
        })
        .to_string(),
        // Can read bare agent path
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "read_asset", "arguments": { "path": "agents/helper" } }
        })
        .to_string(),
        // Unknown profile rejected
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "asset_budget", "arguments": { "profile": "does-not-exist" } }
        })
        .to_string(),
        // Non-git directory returns clean isError: true
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "asset_changelog", "arguments": { "asset": "alpha" } }
        })
        .to_string(),
    ];

    let responses = run_session(&ws, &requests);
    assert_eq!(responses.len(), 4);
    assert_eq!(responses[0]["result"]["isError"], json!(true));
    assert_ne!(responses[1]["result"]["isError"], json!(true));
    assert!(
        responses[1]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Helper body.")
    );
    assert_eq!(responses[2]["result"]["isError"], json!(true));
    assert_eq!(responses[3]["result"]["isError"], json!(true));

    // Initialize git in temp dir and verify asset_changelog returns commit metadata.
    let git_init = Command::new("git")
        .args(["init"])
        .current_dir(root)
        .output();
    if let Ok(out) = git_init
        && out.status.success()
    {
        let _ = Command::new("git")
            .args(["config", "user.email", "test@example.com"])
            .current_dir(root)
            .output();
        let _ = Command::new("git")
            .args(["config", "user.name", "Test User"])
            .current_dir(root)
            .output();
        let _ = Command::new("git")
            .args(["add", "."])
            .current_dir(root)
            .output();
        let commit_out = Command::new("git")
            .args(["commit", "-m", "feat: add alpha skill"])
            .current_dir(root)
            .output();
        if let Ok(c) = commit_out
            && c.status.success()
        {
            let log_req = vec![
                json!({
                    "jsonrpc": "2.0",
                    "id": 20,
                    "method": "tools/call",
                    "params": {
                        "name": "asset_changelog",
                        "arguments": { "asset": "alpha", "limit": 5 }
                    }
                })
                .to_string(),
            ];
            let log_res = run_session(&ws, &log_req);
            assert_eq!(log_res.len(), 1);
            assert_ne!(log_res[0]["result"]["isError"], json!(true));
            let log_text = log_res[0]["result"]["content"][0]["text"].as_str().unwrap();
            let log_json: Value = serde_json::from_str(log_text).unwrap();
            let commits = log_json["commits"].as_array().unwrap();
            assert_eq!(commits.len(), 1);
            assert_eq!(commits[0]["subject"], json!("feat: add alpha skill"));
            assert!(!commits[0]["hash"].as_str().unwrap().is_empty());
            assert!(!commits[0]["date"].as_str().unwrap().is_empty());
        }
    }
}

#[test]
fn mcp_guide_workspace_and_recommend_workflow_return_guidance_and_validate_args() {
    let ws = starter_workspace();
    let requests = vec![
        json!({
            "jsonrpc": "2.0",
            "id": 100,
            "method": "tools/call",
            "params": {
                "name": "guide_workspace",
                "arguments": {}
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 101,
            "method": "tools/call",
            "params": {
                "name": "guide_workspace",
                "arguments": {
                    "budgetLimit": 100,
                    "includeUsage": false,
                    "staleDays": 30
                }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 102,
            "method": "tools/call",
            "params": {
                "name": "guide_workspace",
                "arguments": { "budgetLimit": 0 }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 103,
            "method": "tools/call",
            "params": {
                "name": "recommend_workflow",
                "arguments": {
                    "task": "review a diff and write release notes",
                    "limit": 5
                }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 104,
            "method": "tools/call",
            "params": {
                "name": "recommend_workflow",
                "arguments": {
                    "task": "review a diff",
                    "limit": 99
                }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 105,
            "method": "tools/call",
            "params": {
                "name": "recommend_workflow",
                "arguments": {
                    "task": "   "
                }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 106,
            "method": "tools/call",
            "params": {
                "name": "recommend_workflow",
                "arguments": {
                    "task": "review a diff",
                    "limit": 0
                }
            }
        })
        .to_string(),
    ];

    let responses = run_session(&ws, &requests);
    assert_eq!(responses.len(), 7);

    // 1. guide_workspace default args
    assert_eq!(responses[0]["id"], json!(100));
    assert_ne!(responses[0]["result"]["isError"], json!(true));
    let guide_text = responses[0]["result"]["content"][0]["text"]
        .as_str()
        .expect("guide_workspace text");
    let guide_json: Value = serde_json::from_str(guide_text).expect("guide_workspace JSON");
    assert!(guide_json["health_score"].as_u64().unwrap_or(999) <= 100);
    assert!(!guide_json["grade"].as_str().unwrap_or("").trim().is_empty());
    assert_eq!(
        guide_json["pillars"].as_array().map(Vec::len),
        Some(6),
        "expected 6 health pillars"
    );
    assert!(guide_json["actions"].is_array());
    assert!(guide_json["active_assets"].as_u64().unwrap_or(0) > 0);
    assert!(guide_json["total_tokens"].as_u64().unwrap_or(0) > 0);

    // 2. guide_workspace with tight budgetLimit triggers budget action
    assert_eq!(responses[1]["id"], json!(101));
    assert_ne!(responses[1]["result"]["isError"], json!(true));
    let tight_text = responses[1]["result"]["content"][0]["text"]
        .as_str()
        .expect("guide_workspace tight budget text");
    let tight_json: Value = serde_json::from_str(tight_text).unwrap();
    let has_budget_action = tight_json["actions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["id"] == json!("tune-description:budget"));
    assert!(has_budget_action, "expected tune-description:budget action");

    // 3. guide_workspace rejects non-positive budgetLimit
    assert_eq!(responses[2]["id"], json!(102));
    assert_eq!(responses[2]["result"]["isError"], json!(true));

    // 4. recommend_workflow returns ranked recommendations and workflow chain
    assert_eq!(responses[3]["id"], json!(103));
    assert_ne!(responses[3]["result"]["isError"], json!(true));
    let rec_text = responses[3]["result"]["content"][0]["text"]
        .as_str()
        .expect("recommend_workflow text");
    let rec_json: Value = serde_json::from_str(rec_text).expect("recommend_workflow JSON");
    assert_eq!(
        rec_json["task"],
        json!("review a diff and write release notes")
    );
    let recs = rec_json["recommendations"]
        .as_array()
        .expect("recommendations array");
    assert!(!recs.is_empty());
    assert!(recs.len() <= 5);
    assert!(rec_json["recommended_plugins"].is_array());
    let workflow = rec_json["workflow"].as_array().expect("workflow array");
    assert!(
        workflow.len() >= 2,
        "expected multi-step workflow for review + release notes"
    );

    // 5. recommend_workflow clamps limit > 20 to 20
    assert_eq!(responses[4]["id"], json!(104));
    assert_ne!(responses[4]["result"]["isError"], json!(true));
    let clamped_text = responses[4]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let clamped_json: Value = serde_json::from_str(clamped_text).unwrap();
    assert!(clamped_json["recommendations"].as_array().unwrap().len() <= 20);

    // 6. recommend_workflow rejects empty/whitespace task
    assert_eq!(responses[5]["id"], json!(105));
    assert_eq!(responses[5]["result"]["isError"], json!(true));
    assert!(
        responses[5]["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("task must not be empty")
    );

    // 7. recommend_workflow rejects limit < 1
    assert_eq!(responses[6]["id"], json!(106));
    assert_eq!(responses[6]["result"]["isError"], json!(true));
}

#[test]
fn mcp_resolve_skill_returns_ranked_skill_body_and_workflow() {
    let ws = starter_workspace();
    let requests = vec![
        json!({
            "jsonrpc": "2.0",
            "id": 200,
            "method": "tools/list"
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 201,
            "method": "tools/call",
            "params": {
                "name": "resolve_skill",
                "arguments": {
                    "query": "security audit auth tokens",
                    "include_body": true
                }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 202,
            "method": "tools/call",
            "params": {
                "name": "resolve_skill",
                "arguments": {
                    "query": "review a diff and write release notes",
                    "limit": 2,
                    "include_body": false
                }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 203,
            "method": "tools/call",
            "params": {
                "name": "resolve_skill",
                "arguments": {
                    "query": "   "
                }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 204,
            "method": "tools/call",
            "params": {
                "name": "resolve_skill",
                "arguments": {
                    "query": "review a diff",
                    "limit": 0
                }
            }
        })
        .to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 205,
            "method": "tools/call",
            "params": {
                "name": "resolve_skill",
                "arguments": {
                    "query": "review a diff",
                    "include_body": "yes"
                }
            }
        })
        .to_string(),
    ];

    let responses = run_session(&ws, &requests);
    assert_eq!(responses.len(), 6);

    // 1. tools/list reports 9 tools including resolve_skill
    let tools = responses[0]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 9);
    assert!(tools.iter().any(|t| t["name"] == json!("resolve_skill")));

    // 2. resolve_skill returns ranked matches with body when include_body is true
    assert_eq!(responses[1]["id"], json!(201));
    assert_ne!(responses[1]["result"]["isError"], json!(true));
    let res1_text = responses[1]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let res1: Value = serde_json::from_str(res1_text).unwrap();
    assert_eq!(res1["query"], json!("security audit auth tokens"));
    let matches1 = res1["matches"].as_array().unwrap();
    assert!(!matches1.is_empty());
    assert!(matches1.len() <= 3);
    assert_eq!(matches1[0]["name"], json!("security-audit"));
    assert_eq!(matches1[0]["path"], json!("skills/security-audit"));
    assert_eq!(matches1[0]["type"], json!("skill"));
    assert!(matches1[0]["confidence"].as_f64().unwrap_or(0.0) > 0.0);
    assert!(!matches1[0]["matched_terms"].as_array().unwrap().is_empty());
    let body = matches1[0]["body"].as_str().expect("body must be included");
    assert!(body.contains("name: security-audit"));
    assert!(res1["workflow"].is_array());

    // 3. include_body: false omits body and respects limit: 2, returns workflow
    assert_eq!(responses[2]["id"], json!(202));
    assert_ne!(responses[2]["result"]["isError"], json!(true));
    let res2: Value = serde_json::from_str(
        responses[2]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let matches2 = res2["matches"].as_array().unwrap();
    assert!(!matches2.is_empty());
    assert!(matches2.len() <= 2);
    assert!(matches2[0].get("body").is_none());
    assert!(res2["workflow"].as_array().unwrap().len() >= 2);

    // 4-6. Validation errors
    assert_eq!(responses[3]["result"]["isError"], json!(true));
    assert_eq!(responses[4]["result"]["isError"], json!(true));
    assert_eq!(responses[5]["result"]["isError"], json!(true));

    // 7. resolve_skill also returns agent bodies on demand
    let agent_res = run_session(
        &ws,
        &[json!({
            "jsonrpc": "2.0",
            "id": 206,
            "method": "tools/call",
            "params": {
                "name": "resolve_skill",
                "arguments": {
                    "query": "security reviewer adversarial inspection",
                    "limit": 3,
                    "include_body": true
                }
            }
        })
        .to_string()],
    );
    assert_eq!(agent_res.len(), 1);
    assert_ne!(agent_res[0]["result"]["isError"], json!(true));
    let agent_json: Value = serde_json::from_str(
        agent_res[0]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let agent_match = agent_json["matches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == json!("security-reviewer"))
        .expect("security-reviewer agent should be matched");
    assert_eq!(agent_match["type"], json!("agent"));
    assert!(
        agent_match["body"]
            .as_str()
            .unwrap_or("")
            .contains("name: security-reviewer")
    );
}
