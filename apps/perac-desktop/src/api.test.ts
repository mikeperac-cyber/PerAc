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
  HEALTH_UPDATED_EVENT,
  applyPrune,
  deriveHealthSnapshot,
  filterCatalogueAssets,
  getOverview,
  getSettings,
  getUsageAndPrune,
  getWorkspaceStatus,
  importSkill,
  initWorkspace,
  isUninitialized,
  listCatalogue,
  listEvalSuite,
  listOllamaModels,
  onHealthUpdated,
  openInEditor,
  overrideEvalVerdict,
  profileIncludesAsset,
  repairHarnesses,
  runEval,
  runRoute,
  saveSettings,
  selectWorkspace,
  setAssetStatus,
  setProfileMembership,
  summarizeSyncActions,
  syncHarnesses,
  type CatalogueAssetDto,
  type CatalogueProfileDto,
  type OverviewDto,
  type SyncReport,
  type WorkspaceStatus,
} from "./api";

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
      budgetLimit: 800,
      staleDays: 90,
    });
    expect(invokeMock).toHaveBeenLastCalledWith("save_settings", {
      settings: {
        workspacePath: "C:/work/.perac",
        ollamaUrl: "http://127.0.0.1:11434",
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
    });

    await syncHarnesses({ target: "cursor", profile: "build", apply: true });
    expect(invokeMock).toHaveBeenLastCalledWith("sync_harnesses", {
      target: "cursor",
      profile: "build",
      apply: true,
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

  it("sends exact camelCase keys for eval, route, and usage/prune commands", async () => {
    await listOllamaModels();
    expect(invokeMock).toHaveBeenLastCalledWith("list_ollama_models");

    await listEvalSuite();
    expect(invokeMock).toHaveBeenLastCalledWith("list_eval_suite");

    await runRoute({ model: "qwen2.5:7b", timeoutSecs: 45 });
    expect(invokeMock).toHaveBeenLastCalledWith("run_route", {
      model: "qwen2.5:7b",
      timeoutSecs: 45,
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
      activeAssets: 4,
      profileBudgets: [],
      collisions: [],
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
