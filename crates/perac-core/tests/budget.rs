use std::fs;
use std::path::PathBuf;

use perac_core::budget::{by_profile, carried, collisions, for_profile, measure, total};
use perac_core::text::{coverage, estimate_tokens, jaccard, parse_duration_days, token_set};
use perac_core::{AssetType, BudgetItem, Status, Workspace};

#[test]
fn profile_filtering_distinguishes_skill_and_agent_with_same_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("skills/audit")).unwrap();
    fs::write(
        root.join("skills/audit/SKILL.md"),
        "---\nname: audit\ndescription: Use when auditing code changes for correctness.\n---\n",
    )
    .unwrap();

    fs::create_dir_all(root.join("agents")).unwrap();
    fs::write(
        root.join("agents/audit.md"),
        "---\nname: audit\ndescription: Use when running an autonomous audit subagent.\n---\n",
    )
    .unwrap();

    fs::create_dir_all(root.join("profiles")).unwrap();
    fs::write(
        root.join("profiles/skills-only.json"),
        r#"{"description":"Skills only","skills":["audit"],"agents":[],"mcp":[]}"#,
    )
    .unwrap();
    fs::write(
        root.join("profiles/agents-only.json"),
        r#"{"description":"Agents only","skills":[],"agents":["audit"],"mcp":[]}"#,
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let items = measure(&ws);
    assert_eq!(items.len(), 2);

    let skill_selected = for_profile(&ws, &items, "skills-only").unwrap();
    assert_eq!(skill_selected.len(), 1);
    assert_eq!(skill_selected[0].path, "skills/audit");
    assert_eq!(skill_selected[0].asset_type, AssetType::Skill);

    let agent_selected = for_profile(&ws, &items, "agents-only").unwrap();
    assert_eq!(agent_selected.len(), 1);
    assert_eq!(agent_selected[0].path, "agents/audit.md");
    assert_eq!(agent_selected[0].asset_type, AssetType::Agent);

    assert!(for_profile(&ws, &items, "missing").is_err());
}

#[test]
fn collisions_and_duration_parsing_work() {
    assert_eq!(parse_duration_days("0").unwrap(), 0);
    assert_eq!(parse_duration_days("30").unwrap(), 30);
    assert_eq!(parse_duration_days("90d").unwrap(), 90);
    assert_eq!(parse_duration_days(" 90D ").unwrap(), 90);
    assert_eq!(parse_duration_days("2w").unwrap(), 14);
    assert_eq!(parse_duration_days("6m").unwrap(), 180);
    assert_eq!(parse_duration_days("1y").unwrap(), 365);

    assert!(parse_duration_days("").is_err());
    assert!(parse_duration_days("   ").is_err());
    assert!(parse_duration_days("-5").is_err());
    assert!(parse_duration_days("abc").is_err());
    assert!(parse_duration_days("10h").is_err());

    let tokens = token_set("Use when reviewing Rust classes, status, analysis, and builds!");
    assert!(!tokens.contains("use"));
    assert!(!tokens.contains("when"));
    assert!(!tokens.contains("and"));
    assert!(tokens.contains("reviewing"));
    assert!(tokens.contains("rust"));
    assert!(tokens.contains("classe"));
    assert!(tokens.contains("status"));
    assert!(tokens.contains("analysis"));
    assert!(tokens.contains("build"));

    let empty = token_set("");
    assert_eq!(jaccard(&empty, &tokens), 0.0);
    assert_eq!(coverage(&empty, &tokens), 0.0);
    assert_eq!(coverage(&tokens, &empty), 0.0);

    let q = token_set("rust build");
    let d = token_set("rust build deploy release");
    assert_eq!(coverage(&q, &d), 1.0);
    assert_eq!(jaccard(&q, &d), 0.5);

    assert_eq!(estimate_tokens(""), 0);
    assert_eq!(estimate_tokens("abcd"), 1);
    assert_eq!(estimate_tokens("abcde"), 2);

    let items = vec![
        BudgetItem {
            path: "skills/review-a".to_string(),
            asset_type: AssetType::Skill,
            name: "review-a".to_string(),
            tokens: 20,
            status: Status::Active,
            description: "Use when reviewing pull requests for security and design defects."
                .to_string(),
        },
        BudgetItem {
            path: "skills/review-b".to_string(),
            asset_type: AssetType::Skill,
            name: "review-b".to_string(),
            tokens: 20,
            status: Status::Active,
            description: "Use when reviewing pull requests for security and design issues."
                .to_string(),
        },
        BudgetItem {
            path: "skills/perf".to_string(),
            asset_type: AssetType::Skill,
            name: "perf".to_string(),
            tokens: 15,
            status: Status::Active,
            description: "Use when profiling database latency and memory allocation.".to_string(),
        },
    ];

    let found = collisions(&items, 0.5);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].a, "skills/review-a");
    assert_eq!(found[0].b, "skills/review-b");
    assert!(found[0].similarity >= 0.5);
    assert_eq!(found[0].similarity, 0.71);
}

#[test]
fn starter_budget_and_deprecated_exclusion() {
    let starter_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/starter");
    let ws = Workspace::open(starter_root).expect("open templates/starter");

    let items = measure(&ws);
    assert_eq!(items.len(), 22);
    assert!(items.iter().all(|item| item.tokens > 0));
    assert!(
        collisions(&carried(&items), 0.5).is_empty(),
        "starter workspace must have zero description collisions >= 0.5"
    );
    // Sorted by tokens descending, then path ascending.
    for pair in items.windows(2) {
        assert!(
            pair[0].tokens > pair[1].tokens
                || (pair[0].tokens == pair[1].tokens && pair[0].path <= pair[1].path)
        );
    }

    let profiles = by_profile(&ws, &items);
    assert_eq!(profiles.len(), 5);
    let build = profiles
        .iter()
        .find(|p| p.profile == "build")
        .expect("build profile must exist");
    assert_eq!(build.assets, 12);
    assert!(build.tokens > 0 && build.tokens <= 800);

    // Verify deprecated exclusion in both carried() and by_profile().
    let mut mixed = items.clone();
    mixed.push(BudgetItem {
        path: "skills/old".to_string(),
        asset_type: AssetType::Skill,
        name: "old".to_string(),
        tokens: 100,
        status: Status::Deprecated,
        description: "Old skill".to_string(),
    });
    let active_only = carried(&mixed);
    assert_eq!(active_only.len(), items.len());
    assert_eq!(total(&active_only), total(&items));

    let temp = tempfile::tempdir().unwrap();
    let troot = temp.path();
    fs::create_dir_all(troot.join("skills/keep")).unwrap();
    fs::create_dir_all(troot.join("skills/retire")).unwrap();
    fs::create_dir_all(troot.join("profiles")).unwrap();
    fs::write(
        troot.join("skills/keep/SKILL.md"),
        "---\nname: keep\ndescription: Use when keeping active skills.\n---\n",
    )
    .unwrap();
    fs::write(
        troot.join("skills/retire/SKILL.md"),
        "---\nname: retire\ndescription: Use when retiring old skills.\n---\n",
    )
    .unwrap();
    fs::write(
        troot.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n| --- | --- | --- | --- | --- | --- |\n| skill | keep | skills/keep | Active | — | active |\n| skill | retire | skills/retire | Old | — | deprecated |\n",
    )
    .unwrap();
    fs::write(
        troot.join("profiles/all.json"),
        r#"{"description":"All","skills":["*"],"agents":[],"mcp":[]}"#,
    )
    .unwrap();

    let tws = Workspace::open(troot.to_path_buf()).unwrap();
    let titems = measure(&tws);
    assert_eq!(titems.len(), 2);
    let tprofiles = by_profile(&tws, &titems);
    assert_eq!(tprofiles.len(), 1);
    assert_eq!(tprofiles[0].profile, "all");
    assert_eq!(tprofiles[0].assets, 1);
    assert_eq!(
        tprofiles[0].tokens,
        titems
            .iter()
            .find(|i| i.name == "keep")
            .expect("keep item")
            .tokens
    );
}
