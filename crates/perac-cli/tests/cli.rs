use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

const PERAC_BIN: &str = env!("CARGO_BIN_EXE_perac");

fn run_perac(args: &[&str]) -> Output {
    Command::new(PERAC_BIN)
        .args(args)
        .output()
        .expect("failed to execute perac binary")
}

fn stdout_str(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr_str(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn parse_stdout_json(out: &Output) -> Value {
    let raw = stdout_str(out);
    serde_json::from_str(&raw).unwrap_or_else(|err| {
        panic!(
            "expected valid JSON on stdout ({err}):\nstdout:\n{raw}\nstderr:\n{}",
            stderr_str(out)
        )
    })
}

fn run_mcp_session(workspace: &Path, lines: &[Value]) -> Vec<Value> {
    let mut child = Command::new(PERAC_BIN)
        .args(["--workspace"])
        .arg(workspace)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn perac mcp");

    {
        let stdin = child.stdin.as_mut().expect("stdin piped");
        for msg in lines {
            writeln!(stdin, "{msg}").expect("write mcp line");
        }
        stdin.flush().expect("flush mcp stdin");
    }

    let output = child.wait_with_output().expect("wait for perac mcp");
    assert!(
        output.status.success(),
        "perac mcp exited with {:?}, stderr:\n{}",
        output.status.code(),
        stderr_str(&output)
    );

    stdout_str(&output)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            serde_json::from_str::<Value>(line)
                .unwrap_or_else(|err| panic!("invalid JSON-RPC line ({err}): {line}"))
        })
        .collect()
}

#[test]
fn cli_init_starter_check_budget_sync_doctor_and_mcp_handshake() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = tmp.path().join("workspace");
    let ws_str = ws.to_str().unwrap();

    // 1. `perac --workspace <tmp> init --starter` (isolated target/dest) -> exit 0, workspace populated
    let init_claude_dest = tmp.path().join("init-claude/.claude");
    let init_claude_str = init_claude_dest.to_str().unwrap();
    let init_out = run_perac(&[
        "--workspace",
        ws_str,
        "init",
        "--starter",
        "--target",
        "claude",
        "--dest",
        init_claude_str,
    ]);
    assert_eq!(
        init_out.status.code(),
        Some(0),
        "init --starter failed:\nstdout:\n{}\nstderr:\n{}",
        stdout_str(&init_out),
        stderr_str(&init_out)
    );
    assert!(ws.join("INDEX.md").is_file());
    assert!(ws.join("skills/code-review/SKILL.md").is_file());
    assert!(ws.join("agents/asset-auditor.md").is_file());
    assert!(ws.join("profiles/build.json").is_file());
    assert!(ws.join("evals/tasks/code-review-guard.md").is_file());
    assert!(ws.join("evals/routes/core.md").is_file());

    // 2. `perac --workspace <tmp> check --json` -> exit 0, valid JSON with `"ok": true`
    let check_out = run_perac(&["--workspace", ws_str, "check", "--json"]);
    assert_eq!(
        check_out.status.code(),
        Some(0),
        "{}",
        stderr_str(&check_out)
    );
    let check_json = parse_stdout_json(&check_out);
    assert_eq!(check_json["ok"], json!(true));

    // 3. `perac --workspace <tmp> budget --profile build --max 800 --json` -> exit 0, valid JSON with `totalTokens <= 800`
    let budget_out = run_perac(&[
        "--workspace",
        ws_str,
        "budget",
        "--profile",
        "build",
        "--max",
        "800",
        "--json",
    ]);
    assert_eq!(
        budget_out.status.code(),
        Some(0),
        "{}",
        stderr_str(&budget_out)
    );
    let budget_json = parse_stdout_json(&budget_out);
    let total_tokens = budget_json["totalTokens"]
        .as_u64()
        .expect("totalTokens must be a u64");
    assert!(total_tokens > 0 && total_tokens <= 800);

    // 4. `perac --workspace <tmp> sync --target claude --dest <tmp_claude> --apply` -> exit 0
    let claude_dest = tmp.path().join("claude/.claude");
    let claude_dest_str = claude_dest.to_str().unwrap();
    let sync_out = run_perac(&[
        "--workspace",
        ws_str,
        "sync",
        "--target",
        "claude",
        "--dest",
        claude_dest_str,
        "--apply",
    ]);
    assert_eq!(sync_out.status.code(), Some(0), "{}", stderr_str(&sync_out));
    assert!(claude_dest.join("skills/code-review/SKILL.md").is_file());

    // 5. `perac --workspace <tmp> doctor --target claude --dest <tmp_claude> --json` -> exit 0, valid JSON with `"ok": true`
    let doctor_out = run_perac(&[
        "--workspace",
        ws_str,
        "doctor",
        "--target",
        "claude",
        "--dest",
        claude_dest_str,
        "--json",
    ]);
    assert_eq!(
        doctor_out.status.code(),
        Some(0),
        "{}",
        stderr_str(&doctor_out)
    );
    let doctor_json = parse_stdout_json(&doctor_out);
    assert_eq!(doctor_json["ok"], json!(true));

    // 6. `perac --workspace <tmp> route --check` -> exit 0
    let route_out = run_perac(&["--workspace", ws_str, "route", "--check"]);
    assert_eq!(
        route_out.status.code(),
        Some(0),
        "{}",
        stderr_str(&route_out)
    );

    // 7. `perac --workspace <tmp> mcp` stdio handshake -> exact 5 tools
    let responses = run_mcp_session(
        &ws,
        &[
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": { "name": "cli-test", "version": "0.1.0" }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized"
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/list"
            }),
        ],
    );
    assert_eq!(responses.len(), 2);
    let tools = responses[1]["result"]["tools"]
        .as_array()
        .expect("tools array");
    assert_eq!(tools.len(), 5);
    let tool_names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(
        tool_names,
        vec![
            "find_asset",
            "read_asset",
            "asset_budget",
            "asset_changelog",
            "check_workspace",
        ]
    );
}

#[test]
fn cli_rejects_bad_flags_and_preserves_json_strict_exit_codes() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = tmp.path().join("workspace");
    let ws_str = ws.to_str().unwrap();

    let init_claude = tmp.path().join("init-claude/.claude");
    let init_claude_str = init_claude.to_str().unwrap();
    let init_out = run_perac(&[
        "--workspace",
        ws_str,
        "init",
        "--starter",
        "--target",
        "claude",
        "--dest",
        init_claude_str,
    ]);
    assert_eq!(init_out.status.code(), Some(0), "{}", stderr_str(&init_out));

    // 1. `perac --workspace <tmp> route --min 1.5` -> exit 2
    let bad_min = run_perac(&["--workspace", ws_str, "route", "--min", "1.5"]);
    assert_eq!(bad_min.status.code(), Some(2), "{}", stderr_str(&bad_min));

    // 2. `perac --workspace <tmp> route --timeout 0` -> exit 2
    let bad_route_timeout = run_perac(&["--workspace", ws_str, "route", "--timeout", "0"]);
    assert_eq!(
        bad_route_timeout.status.code(),
        Some(2),
        "{}",
        stderr_str(&bad_route_timeout)
    );

    // 3. `perac --workspace <tmp> eval run code-review-guard --model x --timeout 0` -> exit 2
    let bad_eval_timeout = run_perac(&[
        "--workspace",
        ws_str,
        "eval",
        "run",
        "code-review-guard",
        "--model",
        "x",
        "--timeout",
        "0",
    ]);
    assert_eq!(
        bad_eval_timeout.status.code(),
        Some(2),
        "{}",
        stderr_str(&bad_eval_timeout)
    );

    // 4. `perac --workspace <tmp> usage --stale bogus --unused` -> exit 2
    let bad_stale = run_perac(&[
        "--workspace",
        ws_str,
        "usage",
        "--stale",
        "bogus",
        "--unused",
    ]);
    assert_eq!(
        bad_stale.status.code(),
        Some(2),
        "{}",
        stderr_str(&bad_stale)
    );

    // 5. `perac --workspace <tmp> usage --source cursor --json` -> exit 0, valid JSON (`scannedFiles: 0`)
    let cursor_usage = run_perac(&[
        "--workspace",
        ws_str,
        "usage",
        "--source",
        "cursor",
        "--json",
    ]);
    assert_eq!(
        cursor_usage.status.code(),
        Some(0),
        "{}",
        stderr_str(&cursor_usage)
    );
    let usage_json = parse_stdout_json(&cursor_usage);
    assert_eq!(usage_json["scannedFiles"], json!(0));

    // Additional validation & strict exit checks:
    // `--stale` without `--unused` or `--strict` -> exit 2
    let stale_alone = run_perac(&["--workspace", ws_str, "usage", "--stale", "30d"]);
    assert_eq!(stale_alone.status.code(), Some(2));

    // `--strict` with active unused assets exits 1 and still emits valid JSON under `--json`
    let strict_cursor = run_perac(&[
        "--workspace",
        ws_str,
        "usage",
        "--source",
        "cursor",
        "--strict",
        "--json",
    ]);
    assert_eq!(strict_cursor.status.code(), Some(1));
    let strict_json = parse_stdout_json(&strict_cursor);
    assert_eq!(strict_json["scannedFiles"], json!(0));
    assert!(!strict_json["unused"].as_array().unwrap().is_empty());

    // `--threshold` > 1 and `--max` 0 -> exit 2; `--max 1` -> exit 1 with valid JSON
    assert_eq!(
        run_perac(&["--workspace", ws_str, "budget", "--threshold", "1.5"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        run_perac(&["--workspace", ws_str, "budget", "--max", "0"])
            .status
            .code(),
        Some(2)
    );
    let over_budget = run_perac(&["--workspace", ws_str, "budget", "--max", "1", "--json"]);
    assert_eq!(over_budget.status.code(), Some(1));
    let over_json = parse_stdout_json(&over_budget);
    assert_eq!(over_json["over"], json!(true));

    // `--dest` without single `--target` -> exit 2
    assert_eq!(
        run_perac(&["--workspace", ws_str, "sync", "--dest", "x"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        run_perac(&[
            "--workspace",
            ws_str,
            "sync",
            "--target",
            "claude",
            "--target",
            "codex",
            "--dest",
            "x"
        ])
        .status
        .code(),
        Some(2)
    );
}

#[test]
fn cli_init_apply_hook_mcp_empty_non_clobber_dry_run_and_eval_prune_paths() {
    let tmp = tempfile::tempdir().unwrap();

    // 1. Empty init creates valid minimal workspace and check --quiet prints nothing on pass
    let empty_ws = tmp.path().join("empty-ws");
    let empty_str = empty_ws.to_str().unwrap();
    let empty_claude = tmp.path().join("empty-claude/.claude");
    let empty_claude_str = empty_claude.to_str().unwrap();
    let empty_init = run_perac(&[
        "--workspace",
        empty_str,
        "init",
        "--target",
        "claude",
        "--dest",
        empty_claude_str,
    ]);
    assert_eq!(
        empty_init.status.code(),
        Some(0),
        "{}",
        stderr_str(&empty_init)
    );
    for sub in [
        "skills",
        "agents",
        "profiles",
        "evals/tasks",
        "evals/routes",
        "evals/results",
    ] {
        assert!(empty_ws.join(sub).is_dir(), "missing dir {sub}");
    }
    let quiet_check = run_perac(&["--workspace", empty_str, "check", "--quiet"]);
    assert_eq!(quiet_check.status.code(), Some(0));
    assert!(stdout_str(&quiet_check).is_empty());

    // Non-clobbering starter init: pre-existing skill file is preserved
    let partial_ws = tmp.path().join("partial-ws");
    fs::create_dir_all(partial_ws.join("skills/code-review")).unwrap();
    let custom_skill = "---\nname: code-review\ndescription: Use when reviewing a diff, branch or pull request before merge — find correctness, security and design problems, verify them against the code, and report them ordered by impact.\n---\n\n# Custom sentinel preserved\n";
    fs::write(partial_ws.join("skills/code-review/SKILL.md"), custom_skill).unwrap();
    let partial_str = partial_ws.to_str().unwrap();
    let partial_claude = tmp.path().join("partial-claude/.claude");
    let partial_claude_str = partial_claude.to_str().unwrap();
    let non_clobber = run_perac(&[
        "--workspace",
        partial_str,
        "init",
        "--starter",
        "--target",
        "claude",
        "--dest",
        partial_claude_str,
    ]);
    assert_eq!(
        non_clobber.status.code(),
        Some(0),
        "{}",
        stderr_str(&non_clobber)
    );
    assert_eq!(
        fs::read_to_string(partial_ws.join("skills/code-review/SKILL.md")).unwrap(),
        custom_skill
    );
    assert!(partial_ws.join("INDEX.md").is_file());
    assert!(partial_ws.join("skills/simplify/SKILL.md").is_file());

    // 2. Git repo init --starter --apply enables pre-commit hook + registers current_exe() MCP
    let git_ws = tmp.path().join("git-ws");
    fs::create_dir_all(&git_ws).unwrap();
    let git_ok = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&git_ws)
        .status()
        .is_ok_and(|s| s.success());
    assert!(git_ok, "git init failed");

    let claude_base = tmp.path().join("claude-home/.claude");
    let claude_base_str = claude_base.to_str().unwrap();
    let git_ws_str = git_ws.to_str().unwrap();
    let apply_init = run_perac(&[
        "--workspace",
        git_ws_str,
        "init",
        "--starter",
        "--target",
        "claude",
        "--dest",
        claude_base_str,
        "--apply",
    ]);
    assert_eq!(
        apply_init.status.code(),
        Some(0),
        "init --apply failed:\nstdout:\n{}\nstderr:\n{}",
        stdout_str(&apply_init),
        stderr_str(&apply_init)
    );
    let hook_text = fs::read_to_string(git_ws.join("hooks/pre-commit")).unwrap();
    assert!(hook_text.contains("perac check --quiet"));
    let hooks_cfg = Command::new("git")
        .args(["config", "--get", "core.hooksPath"])
        .current_dir(&git_ws)
        .output()
        .unwrap();
    assert_eq!(stdout_str(&hooks_cfg).trim(), "hooks");

    let claude_json_path = tmp.path().join("claude-home/.claude.json");
    let claude_json: Value =
        serde_json::from_str(&fs::read_to_string(&claude_json_path).unwrap()).unwrap();
    let registered_cmd = claude_json["mcpServers"]["perac"]["command"]
        .as_str()
        .expect("mcpServers.perac.command");
    assert_eq!(registered_cmd, PERAC_BIN);

    // 3. Dry-run sync & doctor --fix on Cursor, then --apply repair
    let cursor_base = tmp.path().join("cursor-home/.cursor");
    let cursor_base_str = cursor_base.to_str().unwrap();
    let dry_sync = run_perac(&[
        "--workspace",
        git_ws_str,
        "sync",
        "--target",
        "cursor",
        "--dest",
        cursor_base_str,
    ]);
    assert_eq!(dry_sync.status.code(), Some(0));
    assert!(!cursor_base.join("rules").exists());

    assert_eq!(
        run_perac(&[
            "--workspace",
            git_ws_str,
            "sync",
            "--target",
            "cursor",
            "--dest",
            cursor_base_str,
            "--apply",
        ])
        .status
        .code(),
        Some(0)
    );
    let mdc_path = cursor_base.join("rules/librarian.mdc");
    assert!(mdc_path.is_file());
    assert!(!cursor_base.join("rules/code-review.mdc").exists());
    fs::write(
        &mdc_path,
        "---\ndescription: \"tampered\"\nglobs:\nalwaysApply: false\n---\n",
    )
    .unwrap();

    let broken_doc = run_perac(&[
        "--workspace",
        git_ws_str,
        "doctor",
        "--target",
        "cursor",
        "--dest",
        cursor_base_str,
        "--json",
    ]);
    assert_eq!(broken_doc.status.code(), Some(1));
    assert_eq!(parse_stdout_json(&broken_doc)["ok"], json!(false));

    let fixed_doc = run_perac(&[
        "--workspace",
        git_ws_str,
        "doctor",
        "--target",
        "cursor",
        "--dest",
        cursor_base_str,
        "--fix",
        "--apply",
        "--json",
    ]);
    assert_eq!(fixed_doc.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&fixed_doc)["ok"], json!(true));

    // 4. `eval` default list, `eval check`, `eval override`, and `prune` dry-run/apply guard
    assert_eq!(
        run_perac(&["--workspace", git_ws_str, "eval"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        run_perac(&["--workspace", git_ws_str, "eval", "check"])
            .status
            .code(),
        Some(0)
    );
    let override_out = run_perac(&[
        "--workspace",
        git_ws_str,
        "eval",
        "override",
        "evals/results/librarian-find-2026-12-03.md",
        "--verdict",
        "narrow",
        "--note",
        "tighten scope",
        "--json",
    ]);
    assert_eq!(
        override_out.status.code(),
        Some(0),
        "{}",
        stderr_str(&override_out)
    );
    assert!(
        fs::read_to_string(git_ws.join("evals/results/librarian-find-2026-12-03.md"))
            .unwrap()
            .contains("human_override: true")
    );

    let index_before_prune = fs::read_to_string(git_ws.join("INDEX.md")).unwrap();
    let prune_dry = run_perac(&[
        "--workspace",
        git_ws_str,
        "prune",
        "--source",
        "cursor",
        "--json",
    ]);
    assert_eq!(
        prune_dry.status.code(),
        Some(0),
        "{}",
        stderr_str(&prune_dry)
    );
    let prune_json = parse_stdout_json(&prune_dry);
    assert_eq!(prune_json["apply"], json!(false));
    assert_eq!(
        fs::read_to_string(git_ws.join("INDEX.md")).unwrap(),
        index_before_prune
    );
    // Refuses --apply when zero transcript files were found
    assert_eq!(
        run_perac(&[
            "--workspace",
            git_ws_str,
            "prune",
            "--source",
            "cursor",
            "--apply",
        ])
        .status
        .code(),
        Some(1)
    );
}
