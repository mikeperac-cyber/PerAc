use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use perac_core::checks;
use perac_core::evals::{self, EvalRunOptions, EvalVerdict};
use perac_core::provider::{GenerateRequest, LlmProvider, OllamaProvider};
use perac_core::route::{self, ConfusionPair};
use perac_core::{PeracError, Workspace, parse_frontmatter};

type Responder = Box<dyn Fn(&GenerateRequest) -> Result<String, PeracError> + Send + Sync>;

struct StubProvider {
    name: String,
    models: Vec<String>,
    recorded: Arc<Mutex<Vec<GenerateRequest>>>,
    responder: Responder,
}

impl StubProvider {
    fn new<F>(responder: F) -> Self
    where
        F: Fn(&GenerateRequest) -> Result<String, PeracError> + Send + Sync + 'static,
    {
        Self {
            name: "stub".to_string(),
            models: vec!["stub-model".to_string()],
            recorded: Arc::new(Mutex::new(Vec::new())),
            responder: Box::new(responder),
        }
    }

    fn requests(&self) -> Vec<GenerateRequest> {
        self.recorded.lock().expect("mutex poisoned").clone()
    }
}

impl LlmProvider for StubProvider {
    fn name(&self) -> &str {
        &self.name
    }

    fn list_models(&self) -> Result<Vec<String>, PeracError> {
        Ok(self.models.clone())
    }

    fn generate(&self, req: &GenerateRequest) -> Result<String, PeracError> {
        self.recorded
            .lock()
            .expect("mutex poisoned")
            .push(req.clone());
        (self.responder)(req)
    }
}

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

fn write_skill_fixture(root: &Path, name: &str, description: &str, body: &str) {
    fs::create_dir_all(root.join("skills").join(name)).unwrap();
    fs::write(
        root.join("skills").join(name).join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {description}\n---\n\n{body}\n"),
    )
    .unwrap();
}

#[test]
fn route_runs_offline_and_via_provider_and_computes_confusion_pairs() {
    let starter_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/starter");
    let ws = Workspace::open(starter_root).expect("open templates/starter");

    let suite = route::load_cases(&ws);
    assert!(
        suite.problems.is_empty(),
        "unexpected route problems: {:?}",
        suite.problems
    );
    assert_eq!(suite.cases.len(), 66);

    let lexical = route::run_lexical(&ws, &suite);
    assert_eq!(lexical.total, 66);
    assert_eq!(lexical.results.len(), 66);
    assert!(
        lexical.accuracy >= 0.85,
        "expected lexical accuracy >= 0.85, got {}",
        lexical.accuracy
    );

    let mut scripted_answers: Vec<String> = suite
        .cases
        .iter()
        .map(|case| case.expected.clone())
        .collect();
    // Deliberate miss on case 0: expected `skills/code-review`, choose `skills/simplify`.
    assert_eq!(scripted_answers[0], "skills/code-review");
    scripted_answers[0] = "skills/simplify".to_string();
    let expected_json = serde_json::json!({ "answers": scripted_answers }).to_string();

    let provider = StubProvider::new(move |req| {
        assert!(req.json_mode, "route::run_model must request json_mode");
        assert_eq!(req.model, "qwen2.5:7b");
        Ok(expected_json.clone())
    });

    let model_report = route::run_model(&ws, &suite, &provider, "qwen2.5:7b", 60)
        .expect("run_model should succeed");
    assert_eq!(model_report.total, 66);
    assert_eq!(model_report.right, 65);
    assert!((model_report.accuracy - (65.0 / 66.0)).abs() < 1e-12);
    assert!(!model_report.results[0].ok);
    assert_eq!(
        model_report.results[0].chosen.as_deref(),
        Some("skills/simplify")
    );
    assert_eq!(
        model_report.confusions,
        vec![ConfusionPair {
            pair: "skills/code-review -> skills/simplify".to_string(),
            count: 1,
        }]
    );
}

#[test]
fn route_handles_agents_deprecated_unicode_arrows_and_parse_fallbacks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    write_skill_fixture(
        root,
        "alpha",
        "Use when refactoring legacy modules cleanly.",
        "# Alpha",
    );
    write_skill_fixture(
        root,
        "retired",
        "Use when retiring deprecated workflows.",
        "# Retired",
    );
    fs::create_dir_all(root.join("agents")).unwrap();
    fs::write(
        root.join("agents/auditor.md"),
        "---\nname: auditor\ndescription: Use when auditing workspace assets before commit.\n---\n\n# Auditor\n",
    )
    .unwrap();
    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | alpha | skills/alpha | Use when refactoring legacy modules cleanly. | — | active |\n\
         | skill | retired | skills/retired | Use when retiring deprecated workflows. | — | deprecated |\n\
         | agent | auditor | agents/auditor.md | Use when auditing workspace assets before commit. | — | active |\n",
    )
    .unwrap();

    fs::create_dir_all(root.join("evals/routes")).unwrap();
    fs::write(
        root.join("evals/routes/custom.md"),
        "# Custom routes\n\n\
         - Refactor legacy module -> skills/alpha\n\
         - Audit workspace assets before commit → agents/auditor\n\
         - Broken line without arrow\n\
         - Missing target -> skills/ghost\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let suite = route::load_cases(&ws);
    assert_eq!(suite.problems.len(), 2, "problems: {:?}", suite.problems);
    assert_eq!(suite.cases.len(), 3);

    // Filter down to the two valid cases to check normalized agent routing & deprecated exclusion.
    let valid_suite = route::RouteSuite {
        cases: suite.cases[..2].to_vec(),
        problems: Vec::new(),
    };
    let lexical = route::run_lexical(&ws, &valid_suite);
    assert_eq!(lexical.right, 2);
    assert_eq!(lexical.accuracy, 1.0);

    // Bare JSON array where deprecated `skills/retired` must be rejected to None.
    let array_provider =
        StubProvider::new(|_| Ok(r#"["skills/retired", "agents/auditor"]"#.to_string()));
    let arr_report = route::run_model(&ws, &valid_suite, &array_provider, "m", 30).unwrap();
    assert_eq!(arr_report.results[0].chosen, None);
    assert_eq!(
        arr_report.results[1].chosen.as_deref(),
        Some("agents/auditor")
    );
    assert_eq!(arr_report.right, 1);

    // Numbered line fallback.
    let line_provider = StubProvider::new(|_| {
        Ok("1: `skills/alpha`\n2: agents/auditor\n99: skills/alpha".to_string())
    });
    let line_report = route::run_model(&ws, &valid_suite, &line_provider, "m", 30).unwrap();
    assert_eq!(line_report.right, 2);
    assert_eq!(line_report.accuracy, 1.0);

    // Object with numeric index keys.
    let map_provider =
        StubProvider::new(|_| Ok(r#"{"1":"skills/alpha","2":"agents/auditor"}"#.to_string()));
    let map_report = route::run_model(&ws, &valid_suite, &map_provider, "m", 30).unwrap();
    assert_eq!(map_report.right, 2);
}

#[test]
fn eval_run_and_judge_writes_result_file_and_supports_human_override() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    write_skill_fixture(
        root,
        "guard-check",
        "Use when checking diffs for removed null guards.",
        "# Guard Check\n\nAlways check null/undefined edge cases and cite exact line numbers.",
    );
    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | guard-check | skills/guard-check | Use when checking diffs for removed null guards. | — | active |\n",
    )
    .unwrap();

    fs::create_dir_all(root.join("evals/tasks")).unwrap();
    fs::write(
        root.join("evals/tasks/guard-task.md"),
        "---\nasset: skills/guard-check\nrepeats: 2\n---\n\n\
         # Task: guard check\n\n\
         ## Prompt\n\n\
         Review this JS snippet for empty array handling.\n\n\
         ## Pass criteria\n\n\
         - Flags removed length guard on undefined input.\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let task_set = evals::load_tasks(&ws);
    assert!(
        task_set.problems.is_empty(),
        "problems: {:?}",
        task_set.problems
    );
    assert_eq!(task_set.tasks.len(), 1);
    assert_eq!(task_set.tasks[0].repeats, 2);

    let provider = StubProvider::new(|req| {
        if req.json_mode {
            assert_eq!(req.model, "qwen2.5:14b");
            Ok(serde_json::json!({
                "criteria": [{
                    "criterion": "Flags removed length guard on undefined input.",
                    "baseline": "fail",
                    "with_asset": "pass",
                    "note": "Explicitly caught undefined input crash."
                }],
                "verdict": "keep",
                "summary": "Asset caught the missing null guard missed at baseline."
            })
            .to_string())
        } else if req.system.is_some() {
            assert_eq!(req.model, "llama3.2:latest");
            assert!(
                req.system
                    .as_deref()
                    .unwrap()
                    .contains("Always check null/undefined edge cases")
            );
            Ok("Blocking bug: `orders` may be undefined.".to_string())
        } else {
            assert_eq!(req.model, "llama3.2:latest");
            Ok("Looks good to me.".to_string())
        }
    });

    let opts = EvalRunOptions {
        model: "llama3.2:latest".to_string(),
        judge_model: Some("qwen2.5:14b".to_string()),
        timeout_secs: 60,
        date_override: Some("2026-12-07".to_string()),
    };

    let run = evals::run_and_judge(&ws, "guard-task", &provider, &opts)
        .expect("run_and_judge should succeed");

    assert_eq!(provider.requests().len(), 3);
    assert_eq!(run.task, "guard-task");
    assert_eq!(run.asset, "skills/guard-check");
    assert_eq!(run.model, "llama3.2:latest");
    assert_eq!(run.judge_model, "qwen2.5:14b");
    assert_eq!(run.judge.verdict, EvalVerdict::Keep);
    assert_eq!(run.result_file, "evals/results/guard-task-2026-12-07.md");

    let result_abs = ws.confine(&run.result_file).unwrap();
    assert!(result_abs.is_file());
    let initial_text = fs::read_to_string(&result_abs).unwrap();
    let fm = parse_frontmatter(&initial_text).expect("result frontmatter");
    assert_eq!(fm.get("task").map(String::as_str), Some("guard-task"));
    assert_eq!(
        fm.get("asset").map(String::as_str),
        Some("skills/guard-check")
    );
    assert_eq!(fm.get("recorded").map(String::as_str), Some("2026-12-07"));
    assert_eq!(fm.get("model").map(String::as_str), Some("llama3.2:latest"));
    assert_eq!(fm.get("harness").map(String::as_str), Some("stub"));
    assert_eq!(fm.get("judge").map(String::as_str), Some("qwen2.5:14b"));
    assert_eq!(fm.get("verdict").map(String::as_str), Some("keep"));

    assert!(initial_text.contains("## Baseline"));
    assert!(initial_text.contains("## With asset"));
    assert!(initial_text.contains("## Judge breakdown"));
    assert!(initial_text.contains("## Verdict"));

    // Generated result file must pass workspace validation cleanly.
    let check_report = checks::run(&ws);
    assert!(
        check_report.ok,
        "generated eval result failed checks: {:?}",
        check_report.problems
    );

    // Override verdict to Narrow with note; verify frontmatter updates & judge trail preserved.
    let overridden_path = evals::override_verdict(
        &ws,
        &run.result_file,
        EvalVerdict::Narrow,
        Some("too broad"),
    )
    .expect("override_verdict should succeed");
    assert_eq!(overridden_path, result_abs);

    let updated_text = fs::read_to_string(&result_abs).unwrap();
    let updated_fm = parse_frontmatter(&updated_text).expect("updated frontmatter");
    assert_eq!(
        updated_fm.get("verdict").map(String::as_str),
        Some("narrow")
    );
    assert_eq!(
        updated_fm.get("human_override").map(String::as_str),
        Some("true")
    );
    assert_eq!(
        updated_fm.get("judge").map(String::as_str),
        Some("qwen2.5:14b")
    );
    assert!(updated_text.contains("## Judge breakdown"));
    assert!(updated_text.contains("Asset caught the missing null guard missed at baseline."));
    assert!(updated_text.contains("## Verdict"));
    assert!(updated_text.contains("## Human override"));
    assert!(updated_text.contains("too broad"));

    // Path confinement and prefix guard on override_verdict.
    assert!(evals::override_verdict(&ws, "INDEX.md", EvalVerdict::Keep, None).is_err());
    assert!(evals::override_verdict(&ws, "../escape.md", EvalVerdict::Keep, None).is_err());

    // EvalVerdict string parsing & display helpers.
    assert_eq!("keep".parse::<EvalVerdict>().unwrap(), EvalVerdict::Keep);
    assert_eq!(
        "NARROW".parse::<EvalVerdict>().unwrap(),
        EvalVerdict::Narrow
    );
    assert_eq!(
        "remove".parse::<EvalVerdict>().unwrap(),
        EvalVerdict::Remove
    );
    assert!("invalid".parse::<EvalVerdict>().is_err());
    assert_eq!(EvalVerdict::Remove.to_string(), "remove");
    assert_eq!(EvalVerdict::Keep.as_str(), "keep");
}

#[test]
fn eval_supports_agent_assets_and_reports_invalid_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("agents")).unwrap();
    fs::write(
        root.join("agents/critic.md"),
        "---\nname: critic\ndescription: Use when auditing specs before merge.\n---\n\n# Critic\n\nFlag missing edge cases.\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("evals/tasks")).unwrap();
    fs::write(
        root.join("evals/tasks/critic-audit.md"),
        "---\nasset: agents/critic\n---\n\n## Prompt\n\nAudit this design.\n\n## Pass criteria\n\n- Flags missing failure mode.\n",
    )
    .unwrap();
    fs::write(
        root.join("evals/tasks/broken-task.md"),
        "---\nasset: skills/nonexistent\nrepeats: zero\n---\n\n## Prompt\n\nOnly prompt.\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let set = evals::load_tasks(&ws);
    assert_eq!(set.tasks.len(), 2);
    assert_eq!(set.problems.len(), 3, "problems: {:?}", set.problems);

    let mut provider = StubProvider::new(|req| {
        if req.json_mode {
            Ok(r#"{"criteria":[{"criterion":"Flags missing failure mode.","baseline":"fail","with_asset":"pass","note":"caught timeout"}],"verdict":"keep","summary":"Agent improved coverage."}"#.to_string())
        } else if let Some(sys) = &req.system {
            assert!(sys.contains("Flag missing edge cases."));
            Ok("Missing failure mode: timeout.".to_string())
        } else {
            Ok("Fine.".to_string())
        }
    });
    provider.name = "openai-compat".to_string();

    let res = evals::run_and_judge(
        &ws,
        "critic-audit",
        &provider,
        &EvalRunOptions {
            model: "llama3.2".to_string(),
            judge_model: None,
            timeout_secs: 30,
            date_override: Some("2026-12-07".to_string()),
        },
    )
    .unwrap();

    assert_eq!(res.asset, "agents/critic");
    assert_eq!(res.judge_model, "llama3.2");
    assert_eq!(res.judge.verdict, EvalVerdict::Keep);
    let critic_result_abs = ws
        .confine("evals/results/critic-audit-2026-12-07.md")
        .unwrap();
    assert!(critic_result_abs.is_file());
    let critic_fm = parse_frontmatter(&fs::read_to_string(&critic_result_abs).unwrap())
        .expect("critic result frontmatter");
    assert_eq!(
        critic_fm.get("harness").map(String::as_str),
        Some("openai-compat")
    );
    assert!(
        evals::run_and_judge(
            &ws,
            "broken-task",
            &provider,
            &EvalRunOptions {
                model: "llama3.2".to_string(),
                judge_model: None,
                timeout_secs: 30,
                date_override: None,
            },
        )
        .is_err()
    );
}

#[test]
fn ollama_unreachable_or_malformed_judge_json_writes_no_partial_result() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    write_skill_fixture(
        root,
        "demo",
        "Use when testing malformed judge output.",
        "# Demo",
    );
    fs::create_dir_all(root.join("evals/tasks")).unwrap();
    fs::write(
        root.join("evals/tasks/demo-task.md"),
        "---\nasset: skills/demo\n---\n\n## Prompt\n\nDo demo.\n\n## Pass criteria\n\n- Passes.\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();

    // 1. StubProvider returning malformed judge output must fail and write 0 files under evals/results/.
    let bad_judge = StubProvider::new(|req| {
        if req.json_mode {
            Ok("not json at all".to_string())
        } else {
            Ok("some output".to_string())
        }
    });

    let opts = EvalRunOptions {
        model: "llama3.2".to_string(),
        judge_model: None,
        timeout_secs: 30,
        date_override: Some("2026-12-07".to_string()),
    };

    let err = evals::run_and_judge(&ws, "demo-task", &bad_judge, &opts)
        .expect_err("malformed judge output must error");
    let err_lower = err.to_string().to_ascii_lowercase();
    assert!(
        err_lower.contains("json") && err_lower.contains("judge"),
        "expected error mentioning JSON and judge, got: {err}"
    );
    let results_dir = root.join("evals/results");
    let written_count = if results_dir.exists() {
        fs::read_dir(&results_dir).unwrap().count()
    } else {
        0
    };
    assert_eq!(written_count, 0, "no partial result file may be written");

    // 2. Unreachable Ollama server -> both list_models() and generate() mention `ollama serve`.
    let unreachable = OllamaProvider::new(Some("http://127.0.0.1:1".to_string()));
    assert_eq!(unreachable.base_url(), "http://127.0.0.1:1");

    let tags_err = unreachable
        .list_models()
        .expect_err("unreachable server must error on list_models");
    assert!(
        tags_err.to_string().contains("ollama serve"),
        "expected `ollama serve` hint, got: {tags_err}"
    );

    let gen_err = unreachable
        .generate(&GenerateRequest {
            model: "llama3.2".to_string(),
            system: None,
            prompt: "hi".to_string(),
            json_mode: false,
            timeout_secs: 2,
        })
        .expect_err("unreachable server must error on generate");
    assert!(
        gen_err.to_string().contains("ollama serve"),
        "expected `ollama serve` hint, got: {gen_err}"
    );

    // 3. Local TcpListener returning HTTP 404 {"error":"model 'ghost' not found"} -> `ollama pull ghost`.
    let (base_url, seen_reqs, handle) =
        spawn_mock_http_server("404 Not Found", r#"{"error":"model 'ghost' not found"}"#);
    let provider = OllamaProvider::new(Some(base_url));
    let pull_err = provider
        .generate(&GenerateRequest {
            model: "ghost".to_string(),
            system: Some("sys".to_string()),
            prompt: "hello".to_string(),
            json_mode: true,
            timeout_secs: 5,
        })
        .expect_err("404 missing model must return error");
    handle.join().unwrap();

    assert!(
        pull_err.to_string().contains("ollama pull ghost"),
        "expected `ollama pull ghost` hint, got: {pull_err}"
    );
    let raw_req = &seen_reqs.lock().unwrap()[0];
    assert!(raw_req.starts_with("POST /api/generate "));
    assert!(raw_req.contains(r#""model":"ghost""#));
    assert!(raw_req.contains(r#""format":"json""#));
    assert!(raw_req.contains(r#""stream":false"#));

    // 4. Local TcpListener returning HTTP 200 for /api/tags and /api/generate.
    let (tags_url, _, tags_handle) = spawn_mock_http_server(
        "200 OK",
        r#"{"models":[{"name":"qwen2.5:7b"},{"name":"llama3.2:latest"}]}"#,
    );
    let tags_provider = OllamaProvider::new(Some(format!("{tags_url}/")));
    assert_eq!(tags_provider.base_url(), tags_url);
    let models = tags_provider.list_models().unwrap();
    tags_handle.join().unwrap();
    assert_eq!(models, vec!["llama3.2:latest", "qwen2.5:7b"]);

    let (ok_url, _, ok_handle) =
        spawn_mock_http_server("200 OK", r#"{"response":"{\"ok\":true}"}"#);
    let ok_provider = OllamaProvider::new(Some(ok_url));
    let out = ok_provider
        .generate(&GenerateRequest {
            model: "llama3.2".to_string(),
            system: None,
            prompt: "ping".to_string(),
            json_mode: true,
            timeout_secs: 5,
        })
        .unwrap();
    ok_handle.join().unwrap();
    assert_eq!(out, r#"{"ok":true}"#);
}

#[test]
fn eval_judge_accepts_null_summary_and_note() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    write_skill_fixture(
        root,
        "null-check",
        "Use when testing null JSON fields in judge output.",
        "# Null Check\n\nVerify null edge cases.\n",
    );
    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | null-check | skills/null-check | Use when testing null JSON fields in judge output. | — | active |\n",
    )
    .unwrap();

    fs::create_dir_all(root.join("evals/tasks")).unwrap();
    fs::write(
        root.join("evals/tasks/null-task.md"),
        "---\nasset: skills/null-check\n---\n\n## Prompt\n\nCheck null handling.\n\n## Pass criteria\n\n- Flags null inputs.\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let provider = StubProvider::new(|req| {
        if req.json_mode {
            Ok(r#"{"criteria":[{"criterion":"Flags null inputs.","baseline":"fail","with_asset":"pass","note":null}],"verdict":"keep","summary":null}"#.to_string())
        } else if req.system.is_some() {
            Ok("Null input flagged.".to_string())
        } else {
            Ok("Looks fine.".to_string())
        }
    });

    let run = evals::run_and_judge(
        &ws,
        "null-task",
        &provider,
        &EvalRunOptions {
            model: "llama3.2".to_string(),
            judge_model: None,
            timeout_secs: 30,
            date_override: Some("2026-12-07".to_string()),
        },
    )
    .expect("judge JSON with null summary and note should parse cleanly");

    assert_eq!(run.judge.verdict, EvalVerdict::Keep);
    assert_eq!(run.judge.summary, "");
    assert_eq!(run.judge.criteria.len(), 1);
    assert_eq!(run.judge.criteria[0].note, "");
    assert!(checks::run(&ws).ok);
}

#[test]
fn eval_list_results_parses_frontmatter_and_section_verdicts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("evals/results")).unwrap();

    fs::write(
        root.join("evals/results/README.md"),
        "# Results\n\nIgnored.\n",
    )
    .unwrap();
    fs::write(
        root.join("evals/results/_template.md"),
        "---\ntask: ignored\n---\n",
    )
    .unwrap();
    fs::write(
        root.join("evals/results/legacy-2026-12-03.md"),
        "---\ntask: librarian-find\nasset: skills/librarian\nrecorded: 2026-12-03\nmodel: gpt-6-luna\nharness: codex\n---\n\n# librarian-find\n\n## Verdict\n\n- keep\n",
    )
    .unwrap();
    fs::write(
        root.join("evals/results/judge-2026-12-07.md"),
        "---\ntask: code-review-guard\nasset: skills/code-review\nrecorded: 2026-12-07\nmodel: qwen2.5:7b\nharness: ollama\njudge: llama3.2\nverdict: narrow\nhuman_override: true\n---\n\n# code-review-guard\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let summaries = evals::list_results(&ws);
    assert_eq!(summaries.len(), 2);

    assert_eq!(summaries[0].file, "evals/results/judge-2026-12-07.md");
    assert_eq!(summaries[0].task, "code-review-guard");
    assert_eq!(summaries[0].asset, "skills/code-review");
    assert_eq!(summaries[0].recorded, "2026-12-07");
    assert_eq!(summaries[0].model, "qwen2.5:7b");
    assert_eq!(summaries[0].harness, "ollama");
    assert_eq!(summaries[0].judge.as_deref(), Some("llama3.2"));
    assert_eq!(summaries[0].verdict, Some(EvalVerdict::Narrow));
    assert!(summaries[0].human_override);

    assert_eq!(summaries[1].file, "evals/results/legacy-2026-12-03.md");
    assert_eq!(summaries[1].task, "librarian-find");
    assert_eq!(summaries[1].asset, "skills/librarian");
    assert_eq!(summaries[1].verdict, Some(EvalVerdict::Keep));
    assert_eq!(summaries[1].judge, None);
    assert!(!summaries[1].human_override);
}
