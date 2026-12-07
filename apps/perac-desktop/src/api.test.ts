import { beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock, listenMock } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: listenMock,
}));

import {
  HARNESS_ORDER,
  HEALTH_UPDATED_EVENT,
  applyEvolution,
  applyImport,
  applyPrune,
  createAsset,
  deriveHealthSnapshot,
  detectProject,
  exportPack,
  filterCatalogueAssets,
  generateReport,
  getGuide,
  getHooksStatus,
  getOverview,
  getSettings,
  getUsageAndPrune,
  getWorkspaceStatus,
  importSkill,
  initWorkspace,
  installHooks,
  isUninitialized,
  listCatalogue,
  listEvalSuite,
  listEvolutionHistory,
  listHistory,
  listOllamaModels,
  listProviderModels,
  listTelemetryEvents,
  minePromptGaps,
  onHealthUpdated,
  openInEditor,
  overrideEvalVerdict,
  previewAssetBudget,
  previewImport,
  profileIncludesAsset,
  proposeEvolution,
  recommendForTask,
  repairHarnesses,
  rollbackEvolution,
  runAudit,
  runEval,
  runRoute,
  saveSettings,
  selectWorkspace,
  setAssetStatus,
  setProfileMembership,
  summarizeSyncActions,
  syncHarnesses,
  syncPlugin,
  syncProject,
  type CatalogueAssetDto,
  type CatalogueProfileDto,
  type EvolutionProposal,
  type OverviewDto,
  type SyncReport,
  type WorkspaceStatus,
} from "./api";

describe("HARNESS_ORDER", () => {
  it("lists all 8 v4 harnesses in canonical order", () => {
    expect(HARNESS_ORDER).toEqual([
      "claude",
      "codex",
      "cursor",
      "gemini",
      "opencode",
      "windsurf",
      "cline",
      "copilot",
    ]);
  });
});

describe("isUninitialized", () => {
  it("returns true for uninitialized status with suggestedPath", () => {
    const status: WorkspaceStatus = {
      kind: "uninitialized",
      suggestedPath: "/home/user/.perac",
    };
    expect(isUninitialized(status)).toBe(true);
  });

  it("returns false for ready status and nullish inputs", () => {
    const status: WorkspaceStatus = {
      kind: "ready",
      path: "/home/user/.perac",
    };
    expect(isUninitialized(status)).toBe(false);
    expect(isUninitialized(null)).toBe(false);
    expect(isUninitialized(undefined)).toBe(false);
  });
});

describe("filterCatalogueAssets", () => {
  const sampleAssets: CatalogueAssetDto[] = [
    {
      path: "skills/code-review",
      assetType: "skill",
      name: "code-review",
      description: "Use when reviewing pull requests or diffs for regressions.",
      status: "active",
      harnesses: ["claude", "codex"],
      tokens: 18,
    },
    {
      path: "agents/asset-auditor.md",
      assetType: "agent",
      name: "asset-auditor",
      description: "Use when auditing workspace catalog health and overlap.",
      status: "trial",
      harnesses: ["claude"],
      tokens: 14,
    },
    {
      path: "mcp/perac-tools",
      assetType: "mcp",
      name: "perac-tools",
      description: "Read-only local workspace MCP server.",
      status: "deprecated",
      harnesses: ["cursor", "gemini"],
      tokens: 0,
    },
  ];

  it("returns all assets when filter is empty", () => {
    expect(filterCatalogueAssets(sampleAssets, {})).toHaveLength(3);
  });

  it("filters by text query across name, path, and description case-insensitively", () => {
    expect(
      filterCatalogueAssets(sampleAssets, { query: "CODE-REVIEW" }).map((a) => a.name),
    ).toEqual(["code-review"]);

    expect(
      filterCatalogueAssets(sampleAssets, { query: "agents/asset-auditor.md" }).map(
        (a) => a.name,
      ),
    ).toEqual(["asset-auditor"]);

    expect(
      filterCatalogueAssets(sampleAssets, { query: "REGRESSIONS" }).map((a) => a.name),
    ).toEqual(["code-review"]);
  });

  it("filters by assetType and status together", () => {
    expect(
      filterCatalogueAssets(sampleAssets, {
        assetType: "agent",
        status: "trial",
      }).map((a) => a.name),
    ).toEqual(["asset-auditor"]);

    expect(
      filterCatalogueAssets(sampleAssets, {
        assetType: "skill",
        status: "deprecated",
      }),
    ).toEqual([]);
  });
});

describe("summarizeSyncActions", () => {
  it("counts planned vs skipped actions in dry-run mode without marking mutations applied", () => {
    const dryReport: SyncReport = {
      apply: false,
      actions: [
        {
          harness: "claude",
          asset: "skills/code-review",
          action: "would link",
          applied: false,
          backup: null,
        },
        {
          harness: "cursor",
          asset: "skills/code-review",
          action: "would write",
          applied: false,
          backup: null,
        },
        {
          harness: "codex",
          asset: "skills/code-review",
          action: "skip (linked)",
          applied: false,
          backup: null,
        },
      ],
      skipped: [],
      warnings: [],
    };

    const summary = summarizeSyncActions(dryReport);
    expect(summary.mode).toBe("dry-run");
    expect(summary.total).toBe(3);
    expect(summary.planned).toBe(2);
    expect(summary.applied).toBe(0);
    expect(summary.skipped).toBe(1);
    expect(summary.actionable.map((a) => a.harness)).toEqual(["claude", "cursor"]);
  });

  it("counts applied mutations vs skipped entries when apply is true", () => {
    const appliedReport: SyncReport = {
      apply: true,
      actions: [
        {
          harness: "claude",
          asset: "skills/code-review",
          action: "linked",
          applied: true,
          backup: null,
        },
        {
          harness: "codex",
          asset: "skills/code-review",
          action: "skip (linked)",
          applied: false,
          backup: null,
        },
        {
          harness: "cursor",
          asset: "skills/code-review",
          action: "regenerated",
          applied: true,
          backup: "code-review.mdc.bak-123",
        },
      ],
      skipped: [],
      warnings: [],
    };

    const summary = summarizeSyncActions(appliedReport);
    expect(summary.mode).toBe("applied");
    expect(summary.total).toBe(3);
    expect(summary.planned).toBe(0);
    expect(summary.applied).toBe(2);
    expect(summary.skipped).toBe(1);
    expect(summary.actionable.map((a) => a.backup)).toEqual([
      null,
      "code-review.mdc.bak-123",
    ]);
  });
});

describe("Tauri IPC invoke contracts", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    listenMock.mockReset();
    invokeMock.mockResolvedValue(undefined);
  });

  it("sends exact camelCase keys for init_workspace and workspace commands", async () => {
    await getWorkspaceStatus();
    expect(invokeMock).toHaveBeenLastCalledWith("get_workspace_status");

    await initWorkspace("C:/work/.perac", true);
    expect(invokeMock).toHaveBeenLastCalledWith("init_workspace", {
      path: "C:/work/.perac",
      useStarter: true,
    });

    await selectWorkspace("C:/other/.perac");
    expect(invokeMock).toHaveBeenLastCalledWith("select_workspace", {
      path: "C:/other/.perac",
    });

    await getSettings();
    expect(invokeMock).toHaveBeenLastCalledWith("get_settings");

    await saveSettings({
      workspacePath: "C:/work/.perac",
      ollamaUrl: "http://127.0.0.1:11434",
      provider: "ollama",
      apiUrl: null,
      budgetLimit: 800,
      staleDays: 90,
    });
    expect(invokeMock).toHaveBeenLastCalledWith("save_settings", {
      settings: {
        workspacePath: "C:/work/.perac",
        ollamaUrl: "http://127.0.0.1:11434",
        provider: "ollama",
        apiUrl: null,
        budgetLimit: 800,
        staleDays: 90,
      },
    });
  });

  it("sends exact camelCase keys for catalogue and editor commands", async () => {
    await getOverview();
    expect(invokeMock).toHaveBeenLastCalledWith("get_overview");

    await listCatalogue();
    expect(invokeMock).toHaveBeenLastCalledWith("list_catalogue");

    await setAssetStatus("skills/code-review", "trial");
    expect(invokeMock).toHaveBeenLastCalledWith("set_asset_status", {
      assetPath: "skills/code-review",
      status: "trial",
    });

    await setProfileMembership("build", "skill", "code-review", true);
    expect(invokeMock).toHaveBeenLastCalledWith("set_profile_membership", {
      profile: "build",
      assetType: "skill",
      name: "code-review",
      included: true,
    });

    await importSkill("D:/imports/log-triage", "log-triage");
    expect(invokeMock).toHaveBeenLastCalledWith("import_skill", {
      sourceDir: "D:/imports/log-triage",
      name: "log-triage",
    });

    await importSkill("D:/imports/log-triage");
    expect(invokeMock).toHaveBeenLastCalledWith("import_skill", {
      sourceDir: "D:/imports/log-triage",
      name: null,
    });

    await openInEditor("skills/code-review/SKILL.md");
    expect(invokeMock).toHaveBeenLastCalledWith("open_in_editor", {
      relPath: "skills/code-review/SKILL.md",
    });
  });

  it("sends exact camelCase keys for sync_harnesses and repair_harnesses with dry-run defaults", async () => {
    await syncHarnesses();
    expect(invokeMock).toHaveBeenLastCalledWith("sync_harnesses", {
      target: null,
      profile: null,
      apply: false,
      mode: null,
    });

    await syncHarnesses({
      target: "cursor",
      profile: "build",
      apply: true,
      mode: "lazy",
    });
    expect(invokeMock).toHaveBeenLastCalledWith("sync_harnesses", {
      target: "cursor",
      profile: "build",
      apply: true,
      mode: "lazy",
    });

    await repairHarnesses();
    expect(invokeMock).toHaveBeenLastCalledWith("repair_harnesses", {
      target: null,
      apply: false,
    });

    await repairHarnesses({ target: "claude", apply: true });
    expect(invokeMock).toHaveBeenLastCalledWith("repair_harnesses", {
      target: "claude",
      apply: true,
    });
  });

  it("sends exact camelCase keys for v4 audit, import, pack, project, hooks, history, telemetry, and report commands", async () => {
    await runAudit();
    expect(invokeMock).toHaveBeenLastCalledWith("run_audit");

    await previewImport({ source: "github:acme/skills" });
    expect(invokeMock).toHaveBeenLastCalledWith("preview_import", {
      source: "github:acme/skills",
      nameOverride: null,
      subpath: null,
      gitRef: null,
    });

    await previewImport({
      source: "https://example.com/repo.git",
      nameOverride: "custom-skill",
      subpath: "skills/custom",
      gitRef: "v1.2.0",
    });
    expect(invokeMock).toHaveBeenLastCalledWith("preview_import", {
      source: "https://example.com/repo.git",
      nameOverride: "custom-skill",
      subpath: "skills/custom",
      gitRef: "v1.2.0",
    });

    await applyImport({ source: "D:/packs/team.perac-pack.json" });
    expect(invokeMock).toHaveBeenLastCalledWith("apply_import", {
      source: "D:/packs/team.perac-pack.json",
      nameOverride: null,
      subpath: null,
      gitRef: null,
      allowRisky: false,
    });

    await applyImport({
      source: "github:acme/skills",
      nameOverride: "safe-skill",
      subpath: "skills/safe",
      gitRef: "main",
      allowRisky: true,
    });
    expect(invokeMock).toHaveBeenLastCalledWith("apply_import", {
      source: "github:acme/skills",
      nameOverride: "safe-skill",
      subpath: "skills/safe",
      gitRef: "main",
      allowRisky: true,
    });

    await exportPack({ outPath: "D:/exports/build.perac-pack.json" });
    expect(invokeMock).toHaveBeenLastCalledWith("export_pack", {
      outPath: "D:/exports/build.perac-pack.json",
      profile: null,
      plugin: null,
      name: null,
      allowRisky: false,
    });

    await exportPack({
      outPath: "D:/exports/sec.perac-pack.json",
      profile: "security",
      plugin: null,
      name: "sec-pack",
      allowRisky: true,
    });
    expect(invokeMock).toHaveBeenLastCalledWith("export_pack", {
      outPath: "D:/exports/sec.perac-pack.json",
      profile: "security",
      plugin: null,
      name: "sec-pack",
      allowRisky: true,
    });

    await detectProject("D:/repos/my-app");
    expect(invokeMock).toHaveBeenLastCalledWith("detect_project", {
      projectDir: "D:/repos/my-app",
    });

    await syncProject({ projectDir: "D:/repos/my-app" });
    expect(invokeMock).toHaveBeenLastCalledWith("sync_project", {
      projectDir: "D:/repos/my-app",
      apply: false,
      force: false,
    });

    await syncProject({
      projectDir: "D:/repos/my-app",
      apply: true,
      force: true,
    });
    expect(invokeMock).toHaveBeenLastCalledWith("sync_project", {
      projectDir: "D:/repos/my-app",
      apply: true,
      force: true,
    });

    await getHooksStatus();
    expect(invokeMock).toHaveBeenLastCalledWith("get_hooks_status", {
      targets: null,
    });

    await getHooksStatus(["claude", "gemini"]);
    expect(invokeMock).toHaveBeenLastCalledWith("get_hooks_status", {
      targets: ["claude", "gemini"],
    });

    await installHooks();
    expect(invokeMock).toHaveBeenLastCalledWith("install_hooks", {
      targets: null,
      apply: false,
    });

    await installHooks({ targets: ["claude"], apply: true });
    expect(invokeMock).toHaveBeenLastCalledWith("install_hooks", {
      targets: ["claude"],
      apply: true,
    });

    await listHistory();
    expect(invokeMock).toHaveBeenLastCalledWith("list_history", {
      limit: null,
    });

    await listHistory(15);
    expect(invokeMock).toHaveBeenLastCalledWith("list_history", {
      limit: 15,
    });

    await listTelemetryEvents();
    expect(invokeMock).toHaveBeenLastCalledWith("list_telemetry_events", {
      limit: null,
    });

    await listTelemetryEvents(25);
    expect(invokeMock).toHaveBeenLastCalledWith("list_telemetry_events", {
      limit: 25,
    });

    await generateReport("svg");
    expect(invokeMock).toHaveBeenLastCalledWith("generate_report", {
      format: "svg",
    });

    await generateReport("markdown");
    expect(invokeMock).toHaveBeenLastCalledWith("generate_report", {
      format: "markdown",
    });
  });

  it("sends exact camelCase keys for eval, route, and usage/prune commands", async () => {
    await listOllamaModels();
    expect(invokeMock).toHaveBeenLastCalledWith("list_ollama_models");

    await listEvalSuite();
    expect(invokeMock).toHaveBeenLastCalledWith("list_eval_suite");

    await runRoute({ model: "qwen2.5:7b", timeoutSecs: 45 });
    expect(invokeMock).toHaveBeenLastCalledWith("run_route", {
      model: "qwen2.5:7b",
      timeoutSecs: 45,
      provider: null,
      apiUrl: null,
    });

    await runRoute({
      model: "local-qwen",
      timeoutSecs: 30,
      provider: "openai-compat",
      apiUrl: "http://127.0.0.1:1234/v1",
    });
    expect(invokeMock).toHaveBeenLastCalledWith("run_route", {
      model: "local-qwen",
      timeoutSecs: 30,
      provider: "openai-compat",
      apiUrl: "http://127.0.0.1:1234/v1",
    });

    await runEval({
      taskName: "librarian-find",
      model: "qwen2.5:7b",
      judge: "llama3.2:latest",
      timeoutSecs: 120,
    });
    expect(invokeMock).toHaveBeenLastCalledWith("run_eval", {
      taskName: "librarian-find",
      model: "qwen2.5:7b",
      judge: "llama3.2:latest",
      timeoutSecs: 120,
      provider: null,
      apiUrl: null,
    });

    await runEval({
      taskName: "librarian-find",
      model: "local-qwen",
      judge: null,
      timeoutSecs: 90,
      provider: "openai-compat",
      apiUrl: "http://127.0.0.1:1234/v1",
    });
    expect(invokeMock).toHaveBeenLastCalledWith("run_eval", {
      taskName: "librarian-find",
      model: "local-qwen",
      judge: null,
      timeoutSecs: 90,
      provider: "openai-compat",
      apiUrl: "http://127.0.0.1:1234/v1",
    });

    await overrideEvalVerdict({
      resultFile: "evals/results/librarian-find-2026-12-03.md",
      verdict: "narrow",
      note: "Too broad on generic repo lookups",
    });
    expect(invokeMock).toHaveBeenLastCalledWith("override_eval_verdict", {
      resultFile: "evals/results/librarian-find-2026-12-03.md",
      verdict: "narrow",
      note: "Too broad on generic repo lookups",
    });

    await getUsageAndPrune({ days: 60, staleDays: 90 });
    expect(invokeMock).toHaveBeenLastCalledWith("get_usage_and_prune", {
      days: 60,
      staleDays: 90,
    });

    await applyPrune({ days: 60, staleDays: 90 });
    expect(invokeMock).toHaveBeenLastCalledWith("apply_prune", {
      days: 60,
      staleDays: 90,
    });
  });

  it("sends exact camelCase keys for v3 guide, evolution, plugin, scaffold, and provider commands", async () => {
    await getGuide();
    expect(invokeMock).toHaveBeenLastCalledWith("get_guide", {
      includeUsage: false,
    });

    await getGuide(true);
    expect(invokeMock).toHaveBeenLastCalledWith("get_guide", {
      includeUsage: true,
    });

    await recommendForTask("audit auth endpoint");
    expect(invokeMock).toHaveBeenLastCalledWith("recommend_for_task", {
      task: "audit auth endpoint",
      limit: null,
    });

    await recommendForTask("audit auth endpoint", 6);
    expect(invokeMock).toHaveBeenLastCalledWith("recommend_for_task", {
      task: "audit auth endpoint",
      limit: 6,
    });

    await proposeEvolution();
    expect(invokeMock).toHaveBeenLastCalledWith("propose_evolution", {
      model: null,
      provider: null,
      apiUrl: null,
      timeoutSecs: null,
      maxProposals: null,
    });

    await proposeEvolution({
      model: "qwen2.5:7b",
      provider: "openai-compat",
      apiUrl: "http://127.0.0.1:1234/v1",
      timeoutSecs: 90,
      maxProposals: 5,
    });
    expect(invokeMock).toHaveBeenLastCalledWith("propose_evolution", {
      model: "qwen2.5:7b",
      provider: "openai-compat",
      apiUrl: "http://127.0.0.1:1234/v1",
      timeoutSecs: 90,
      maxProposals: 5,
    });

    const sampleProposals: EvolutionProposal[] = [
      {
        id: "rewrite-skill-code-review",
        kind: "rewrite-description",
        asset_path: "skills/code-review",
        target_file: "skills/code-review/SKILL.md",
        title: "Sharpen description for skills/code-review",
        rationale: "Disambiguates against review-triage",
        before_text: "Use when reviewing code.",
        after_text: "Use when reviewing pull request diffs before merge.",
        metrics: {
          before_accuracy: 0.75,
          after_accuracy: 1.0,
          before_collisions: 1,
          after_collisions: 0,
        },
        verified_improvement: true,
      },
    ];

    await applyEvolution(sampleProposals, false);
    expect(invokeMock).toHaveBeenLastCalledWith("apply_evolution", {
      proposals: sampleProposals,
      apply: false,
    });

    await listEvolutionHistory();
    expect(invokeMock).toHaveBeenLastCalledWith("list_evolution_history");

    await rollbackEvolution("20261207-120000", true);
    expect(invokeMock).toHaveBeenLastCalledWith("rollback_evolution", {
      id: "20261207-120000",
      apply: true,
    });

    await minePromptGaps();
    expect(invokeMock).toHaveBeenLastCalledWith("mine_prompt_gaps", {
      days: null,
      minCount: null,
      maxGaps: null,
    });

    await minePromptGaps({ days: 60, minCount: 4, maxGaps: 8 });
    expect(invokeMock).toHaveBeenLastCalledWith("mine_prompt_gaps", {
      days: 60,
      minCount: 4,
      maxGaps: 8,
    });

    await syncPlugin({ plugin: "build", apply: false });
    expect(invokeMock).toHaveBeenLastCalledWith("sync_plugin", {
      plugin: "build",
      target: null,
      apply: false,
    });

    await syncPlugin({ plugin: "build", target: "claude", apply: true });
    expect(invokeMock).toHaveBeenLastCalledWith("sync_plugin", {
      plugin: "build",
      target: "claude",
      apply: true,
    });

    await createAsset({
      assetType: "skill",
      name: "api-guard",
      description: "Use when checking HTTP API contracts before release.",
      harnesses: ["claude", "codex"],
      withEval: true,
    });
    expect(invokeMock).toHaveBeenLastCalledWith("create_asset", {
      assetType: "skill",
      name: "api-guard",
      description: "Use when checking HTTP API contracts before release.",
      harnesses: ["claude", "codex"],
      withEval: true,
    });

    await previewAssetBudget("api-guard", "Use when checking HTTP API contracts.");
    expect(invokeMock).toHaveBeenLastCalledWith("preview_asset_budget", {
      name: "api-guard",
      description: "Use when checking HTTP API contracts.",
    });

    await listProviderModels();
    expect(invokeMock).toHaveBeenLastCalledWith("list_provider_models", {
      provider: null,
      apiUrl: null,
    });

    await listProviderModels({
      provider: "openai-compat",
      apiUrl: "http://127.0.0.1:1234/v1",
    });
    expect(invokeMock).toHaveBeenLastCalledWith("list_provider_models", {
      provider: "openai-compat",
      apiUrl: "http://127.0.0.1:1234/v1",
    });
  });

  it("subscribes to perac://health-updated event", async () => {
    const unlisten = vi.fn();
    listenMock.mockResolvedValue(unlisten);
    const handler = vi.fn();

    const ret = await onHealthUpdated(handler);
    expect(ret).toBe(unlisten);
    expect(listenMock).toHaveBeenCalledWith(
      HEALTH_UPDATED_EVENT,
      expect.any(Function),
    );

    const callback = listenMock.mock.calls[0][1] as (event: {
      payload: unknown;
    }) => void;
    const snapshot = {
      level: "ok",
      problems: 0,
      driftedOrDangling: 0,
      overBudget: false,
      summary: "All harnesses healthy",
    };
    callback({ payload: snapshot });
    expect(handler).toHaveBeenCalledWith(snapshot);
  });
});

describe("profileIncludesAsset and deriveHealthSnapshot", () => {
  it("handles explicit names, wildcards, and non-profile plugins", () => {
    const profile: CatalogueProfileDto = {
      name: "build",
      description: "Build profile",
      skills: ["*"],
      agents: ["asset-auditor"],
      mcp: [],
    };

    expect(
      profileIncludesAsset(profile, { assetType: "skill", name: "anything" }),
    ).toBe(true);
    expect(
      profileIncludesAsset(profile, {
        assetType: "agent",
        name: "asset-auditor",
      }),
    ).toBe(true);
    expect(
      profileIncludesAsset(profile, { assetType: "agent", name: "other" }),
    ).toBe(false);
    expect(
      profileIncludesAsset(profile, { assetType: "plugin", name: "foo" }),
    ).toBe(false);
  });

  it("derives ok, drift, and error health levels consistently with Rust watcher", () => {
    const baseOverview: OverviewDto = {
      workspacePath: "/ws",
      checks: {
        ok: true,
        assets: 4,
        problems: [],
        warnings: [],
        notes: [],
        details: [],
      },
      doctor: {
        ok: true,
        per_harness: [
          {
            target: "claude",
            present: true,
            sync_mode: "full",
            linked: 4,
            missing: 0,
            dangling: 0,
            foreign: 0,
            copy: 0,
            drifted: 0,
            orphan: 0,
            expected: 4,
          },
        ],
        repairs: [],
        hook_enabled: true,
        warnings: [],
        errors: [],
      },
      totalTokens: 500,
      lazyTokens: 60,
      activeAssets: 4,
      profileBudgets: [],
      collisions: [],
      audit: {
        trust_score: 100,
        grade: "A",
        files_scanned: 12,
        findings: [],
        waived_count: 0,
      },
      guide: {
        health_score: 95,
        grade: "A",
        trust_score: 100,
        audit_findings: 0,
        pillars: [],
        actions: [],
        routing_accuracy: 1,
        active_assets: 4,
        total_tokens: 500,
      },
      history: [],
    };

    expect(deriveHealthSnapshot(baseOverview, 800)).toEqual({
      level: "ok",
      problems: 0,
      driftedOrDangling: 0,
      overBudget: false,
      summary: "All harnesses healthy",
    });

    expect(deriveHealthSnapshot(baseOverview, 400).level).toBe("drift");

    const drifted = {
      ...baseOverview,
      doctor: {
        ...baseOverview.doctor,
        per_harness: [
          { ...baseOverview.doctor.per_harness[0], drifted: 2 },
        ],
        errors: ["claude: skills/a: drifted", "claude: skills/b: drifted"],
      },
    };
    expect(deriveHealthSnapshot(drifted, 800)).toEqual({
      level: "drift",
      problems: 0,
      driftedOrDangling: 2,
      overBudget: false,
      summary: "2 links drifted/dangling",
    });

    const broken = {
      ...baseOverview,
      checks: {
        ...baseOverview.checks,
        ok: false,
        problems: ["missing description"],
      },
    };
    expect(deriveHealthSnapshot(broken, 800).level).toBe("error");
  });
});
