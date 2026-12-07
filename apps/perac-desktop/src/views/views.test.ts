import { describe, expect, it } from "vitest";
import type {
  AuditFinding,
  ConfusionPair,
  ProposalMetrics,
  PruneCard,
} from "../api";
import {
  buildSparklinePath,
  countActionableDeprecations,
  createSingleFlightRunner,
  filterCommandItems,
  formatOllamaError,
  formatProposalDelta,
  formatProviderError,
  formatTokenSavings,
  groupPruneCards,
  healthScoreTone,
  isPruneScanStale,
  nextNewAssetDescription,
  parseStaleDaysDraft,
  resolveOverviewSyncMode,
  sortAuditFindingsBySeverity,
  sortConfusionPairs,
  trustGradeTone,
  type CommandItem,
} from "./viewHelpers";

describe("formatOllamaError", () => {
  it("provides an ollama serve remediation hint for connection errors", () => {
    const refused = formatOllamaError(
      new Error("connection refused at http://127.0.0.1:11434"),
    );
    expect(refused.headline.toLowerCase()).toContain("unreachable");
    expect(refused.hint).toContain("ollama serve");
    expect(refused.raw).toContain("connection refused");

    const cannotReach = formatOllamaError(
      "cannot reach Ollama at http://127.0.0.1:11434 — start it with: ollama serve",
    );
    expect(cannotReach.hint).toContain("ollama serve");
  });

  it("provides an ollama pull remediation hint for missing/404 model errors", () => {
    const notPulled = formatOllamaError(
      'model "qwen2.5:7b" not pulled — run: ollama pull qwen2.5:7b',
    );
    expect(notPulled.headline.toLowerCase()).toContain("model");
    expect(notPulled.hint).toContain("ollama pull qwen2.5:7b");

    const http404 = formatOllamaError(new Error("HTTP 404 model not found"));
    expect(http404.hint).toContain("ollama pull <model>");
  });

  it("formats unknown strings, Errors, and non-Error values without throwing", () => {
    const strRes = formatOllamaError("unexpected timeout");
    expect(strRes.headline).toBeTruthy();
    expect(strRes.hint).toBeTruthy();
    expect(strRes.raw).toBe("unexpected timeout");

    const nullRes = formatOllamaError(null);
    expect(nullRes.headline).toBeTruthy();
    expect(nullRes.hint).toBeTruthy();
    expect(typeof nullRes.raw).toBe("string");

    const objRes = formatOllamaError({ code: "E_UNKNOWN", detail: 42 });
    expect(objRes.headline).toBeTruthy();
    expect(objRes.raw).toContain("E_UNKNOWN");
  });
});

describe("sortConfusionPairs", () => {
  it("sorts by count descending and breaks ties alphabetically by pair without mutating input", () => {
    const input: ConfusionPair[] = [
      { pair: "zeta -> alpha", count: 2 },
      { pair: "beta -> gamma", count: 5 },
      { pair: "alpha -> beta", count: 2 },
      { pair: "delta -> epsilon", count: 5 },
    ];
    const snapshot = input.map((item) => ({ ...item }));

    const sorted = sortConfusionPairs(input);

    expect(sorted).toEqual([
      { pair: "beta -> gamma", count: 5 },
      { pair: "delta -> epsilon", count: 5 },
      { pair: "alpha -> beta", count: 2 },
      { pair: "zeta -> alpha", count: 2 },
    ]);
    expect(sorted).not.toBe(input);
    expect(input).toEqual(snapshot);
  });
});

describe("groupPruneCards and countActionableDeprecations", () => {
  const sampleCards: PruneCard[] = [
    {
      path: "skills/stale-one",
      asset_type: "skill",
      name: "stale-one",
      status: "active",
      hits: 0,
      last: null,
      has_eval_result: false,
      verdict: "deprecate",
      reason: "0 hits in 90d",
    },
    {
      path: "skills/already-dep",
      asset_type: "skill",
      name: "already-dep",
      status: "deprecated",
      hits: 0,
      last: null,
      has_eval_result: false,
      verdict: "deprecate",
      reason: "already deprecated",
    },
    {
      path: "agents/broad-helper.md",
      asset_type: "agent",
      name: "broad-helper",
      status: "trial",
      hits: 2,
      last: "2026-11-20",
      has_eval_result: true,
      verdict: "narrow",
      reason: "eval verdict narrow",
    },
    {
      path: "skills/core-helper",
      asset_type: "skill",
      name: "core-helper",
      status: "active",
      hits: 14,
      last: "2026-12-06",
      has_eval_result: true,
      verdict: "keep",
      reason: "used 14 times",
    },
  ];

  it("groups cards accurately into deprecate, narrow, and keep buckets", () => {
    const grouped = groupPruneCards(sampleCards);
    expect(grouped.deprecate.map((c) => c.path)).toEqual([
      "skills/stale-one",
      "skills/already-dep",
    ]);
    expect(grouped.narrow.map((c) => c.path)).toEqual([
      "agents/broad-helper.md",
    ]);
    expect(grouped.keep.map((c) => c.path)).toEqual(["skills/core-helper"]);
  });

  it("excludes already-deprecated items from actionable deprecation count", () => {
    expect(countActionableDeprecations(sampleCards)).toBe(1);
    expect(
      countActionableDeprecations([
        {
          ...sampleCards[1],
        },
        sampleCards[2],
        sampleCards[3],
      ]),
    ).toBe(0);
  });
});

describe("isPruneScanStale", () => {
  it("returns true when no scan has completed yet", () => {
    expect(isPruneScanStale({ days: 30, staleDays: 90 }, null)).toBe(true);
  });

  it("returns false when current params match the last scanned params", () => {
    expect(
      isPruneScanStale(
        { days: 30, staleDays: 90 },
        { days: 30, staleDays: 90 },
      ),
    ).toBe(false);
  });

  it("returns true when days or staleDays differs from the last scanned params", () => {
    expect(
      isPruneScanStale(
        { days: 90, staleDays: 90 },
        { days: 30, staleDays: 90 },
      ),
    ).toBe(true);
    expect(
      isPruneScanStale(
        { days: 30, staleDays: 7 },
        { days: 30, staleDays: 90 },
      ),
    ).toBe(true);
  });
});

describe("createSingleFlightRunner", () => {
  it("skips execution when readiness predicate is false", async () => {
    let calls = 0;
    const runner = createSingleFlightRunner(
      async () => {
        calls += 1;
      },
      () => false,
    );

    await runner.trigger();
    expect(calls).toBe(0);
    expect(runner.isInFlight()).toBe(false);
  });

  it("coalesces concurrent triggers without overlapping and runs one trailing refresh", async () => {
    let activeCount = 0;
    let maxConcurrent = 0;
    let calls = 0;
    let releaseFirst: (() => void) | undefined;

    const runner = createSingleFlightRunner(
      async () => {
        calls += 1;
        activeCount += 1;
        maxConcurrent = Math.max(maxConcurrent, activeCount);
        if (calls === 1) {
          await new Promise<void>((resolve) => {
            releaseFirst = resolve;
          });
        }
        activeCount -= 1;
      },
      () => true,
    );

    const p1 = runner.trigger();
    expect(runner.isInFlight()).toBe(true);
    const p2 = runner.trigger();
    const p3 = runner.trigger();
    const p4 = runner.trigger();

    expect(calls).toBe(1);
    expect(p2).toBe(p1);
    expect(p3).toBe(p1);
    expect(p4).toBe(p1);

    releaseFirst?.();
    await p1;

    expect(maxConcurrent).toBe(1);
    expect(calls).toBe(2);
    expect(runner.isInFlight()).toBe(false);
  });

  it("drops queued trailing run if readiness becomes false before completion", async () => {
    let ready = true;
    let calls = 0;
    let releaseFirst: (() => void) | undefined;

    const runner = createSingleFlightRunner(
      async () => {
        calls += 1;
        if (calls === 1) {
          await new Promise<void>((resolve) => {
            releaseFirst = resolve;
          });
        }
      },
      () => ready,
    );

    const p1 = runner.trigger();
    void runner.trigger();
    ready = false;
    releaseFirst?.();
    await p1;

    expect(calls).toBe(1);
    expect(runner.isInFlight()).toBe(false);
  });

  it("clears in-flight state if task throws", async () => {
    const runner = createSingleFlightRunner(async () => {
      throw new Error("boom");
    });

    await expect(runner.trigger()).rejects.toThrow("boom");
    expect(runner.isInFlight()).toBe(false);
  });
});

describe("filterCommandItems", () => {
  const sampleItems: CommandItem[] = [
    {
      id: "view:overview",
      category: "view",
      title: "Overview",
      subtitle: "Health score cockpit",
      keywords: "dashboard checks",
    },
    {
      id: "view:guidance",
      category: "view",
      title: "Guidance & Evolution",
      subtitle: "Evolution Lab and Task Advisor",
      keywords: "evolve propose",
    },
    {
      id: "asset:skills/code-review",
      category: "asset",
      title: "code-review",
      subtitle: "skills/code-review",
      keywords: "review pull request diff",
      badge: "skill",
    },
    {
      id: "plugin:quality-guard",
      category: "plugin",
      title: "quality-guard",
      subtitle: "plugins/quality-guard",
      keywords: "review security audit",
      badge: "v0.1.0",
    },
    {
      id: "action:sync",
      category: "action",
      title: "Sync All Harnesses",
      subtitle: "Apply workspace links",
      keywords: "claude codex cursor gemini",
    },
  ];

  it("returns all items unchanged when query is empty or whitespace", () => {
    const res = filterCommandItems(sampleItems, "   ");
    expect(res).toEqual(sampleItems);
    expect(res).not.toBe(sampleItems);
  });

  it("matches multi-token queries across title, subtitle, keywords, category, and badge", () => {
    expect(
      filterCommandItems(sampleItems, "plugin security").map((i) => i.id),
    ).toEqual(["plugin:quality-guard"]);

    expect(
      filterCommandItems(sampleItems, "skill diff").map((i) => i.id),
    ).toEqual(["asset:skills/code-review"]);
  });

  it("ranks exact and prefix title matches ahead of keyword matches", () => {
    const ranked = filterCommandItems(sampleItems, "review");
    expect(ranked.map((i) => i.id)).toEqual([
      "asset:skills/code-review",
      "plugin:quality-guard",
    ]);

    const exactFirst = filterCommandItems(sampleItems, "code-review");
    expect(exactFirst.map((i) => i.id)).toEqual(["asset:skills/code-review"]);
  });
});

describe("parseStaleDaysDraft", () => {
  it("parses valid positive integer drafts up to 3650", () => {
    expect(parseStaleDaysDraft("1")).toBe(1);
    expect(parseStaleDaysDraft("90")).toBe(90);
    expect(parseStaleDaysDraft(" 3650 ")).toBe(3650);
  });

  it("returns null for empty, zero, negative, non-numeric, or out-of-range drafts", () => {
    expect(parseStaleDaysDraft("")).toBeNull();
    expect(parseStaleDaysDraft("   ")).toBeNull();
    expect(parseStaleDaysDraft("0")).toBeNull();
    expect(parseStaleDaysDraft("-7")).toBeNull();
    expect(parseStaleDaysDraft("3651")).toBeNull();
    expect(parseStaleDaysDraft("12.5")).toBeNull();
    expect(parseStaleDaysDraft("30d")).toBeNull();
  });
});

describe("healthScoreTone", () => {
  it("maps scores into ok, warn, and err bands matching Rust grade thresholds", () => {
    expect(healthScoreTone(100)).toBe("ok");
    expect(healthScoreTone(80)).toBe("ok");
    expect(healthScoreTone(79)).toBe("warn");
    expect(healthScoreTone(55)).toBe("warn");
    expect(healthScoreTone(54)).toBe("err");
    expect(healthScoreTone(0)).toBe("err");
    expect(healthScoreTone(Number.NaN)).toBe("err");
  });
});

describe("formatProposalDelta", () => {
  it("formats improved accuracy and reduced collisions cleanly", () => {
    const metrics: ProposalMetrics = {
      before_accuracy: 0.75,
      after_accuracy: 0.9,
      before_collisions: 2,
      after_collisions: 0,
    };
    expect(formatProposalDelta(metrics)).toEqual({
      accuracyText: "Accuracy: 75% → 90% (+15%)",
      collisionsText: "Collisions: 2 → 0 (-2)",
      accuracyDeltaPct: 15,
      collisionDelta: -2,
    });
  });

  it("handles null baseline accuracy and unchanged collisions", () => {
    const metrics: ProposalMetrics = {
      before_accuracy: null,
      after_accuracy: 1,
      before_collisions: 1,
      after_collisions: 1,
    };
    expect(formatProposalDelta(metrics)).toEqual({
      accuracyText: "Accuracy: N/A → 100%",
      collisionsText: "Collisions: 1 (unchanged)",
      accuracyDeltaPct: null,
      collisionDelta: 0,
    });
  });

  it("handles both accuracies null and negative accuracy delta", () => {
    expect(
      formatProposalDelta({
        before_accuracy: null,
        after_accuracy: null,
        before_collisions: 0,
        after_collisions: 1,
      }),
    ).toEqual({
      accuracyText: "Accuracy: N/A",
      collisionsText: "Collisions: 0 → 1 (+1)",
      accuracyDeltaPct: null,
      collisionDelta: 1,
    });

    expect(
      formatProposalDelta({
        before_accuracy: 0.8,
        after_accuracy: 0.7,
        before_collisions: 0,
        after_collisions: 0,
      }).accuracyText,
    ).toBe("Accuracy: 80% → 70% (-10%)");
  });
});

describe("formatProviderError", () => {
  it("formats openai-compat auth and unreachable errors cleanly", () => {
    const auth = formatProviderError(
      "OpenAI-compatible API authentication failed (HTTP 401)",
      "openai-compat",
    );
    expect(auth.headline).toContain("authentication");
    expect(auth.hint).toContain("PERAC_API_KEY");

    const unreachable = formatProviderError(
      "cannot reach OpenAI-compatible API at http://127.0.0.1:1234/v1",
      "openai-compat",
    );
    expect(unreachable.headline).toContain("unreachable");
    expect(unreachable.hint).toContain("LM Studio");
  });
});

describe("nextNewAssetDescription", () => {
  it("clears default Use when prefix for plugins and restores it for skills/agents when blank", () => {
    expect(nextNewAssetDescription("Use when ", "plugin")).toBe("");
    expect(nextNewAssetDescription("", "skill")).toBe("Use when ");
    expect(nextNewAssetDescription("   ", "agent")).toBe("Use when ");
    expect(
      nextNewAssetDescription("Use when auditing SQL migrations.", "plugin"),
    ).toBe("Use when auditing SQL migrations.");
    expect(
      nextNewAssetDescription("Custom plugin desc", "skill"),
    ).toBe("Custom plugin desc");
  });
});

describe("buildSparklinePath", () => {
  it("returns empty string for fewer than 2 finite values or invalid dimensions", () => {
    expect(buildSparklinePath([], 120, 32)).toBe("");
    expect(buildSparklinePath([95], 120, 32)).toBe("");
    expect(buildSparklinePath([90, Number.NaN], 120, 32)).toBe("");
    expect(buildSparklinePath([80, 90], 0, 32)).toBe("");
    expect(buildSparklinePath([80, 90], 120, 0)).toBe("");
  });

  it("generates an SVG path spanning left-to-right with higher values closer to the top edge", () => {
    const path = buildSparklinePath([40, 70, 100], 120, 32);
    expect(path.startsWith("M")).toBe(true);
    expect(path).toContain(" L");

    const coords = [...path.matchAll(/[ML](-?\d+(?:\.\d+)?),(-?\d+(?:\.\d+)?)/g)].map(
      (m) => ({ x: Number(m[1]), y: Number(m[2]) }),
    );
    expect(coords).toHaveLength(3);
    expect(coords[0].x).toBeLessThan(coords[1].x);
    expect(coords[1].x).toBeLessThan(coords[2].x);
    expect(coords[0].y).toBeGreaterThan(coords[1].y);
    expect(coords[1].y).toBeGreaterThan(coords[2].y);
  });

  it("handles constant series flatly without NaN", () => {
    const flat = buildSparklinePath([90, 90, 90], 100, 30);
    expect(flat).not.toContain("NaN");
    const ys = [...flat.matchAll(/[ML]\d+(?:\.\d+)?,(\d+(?:\.\d+)?)/g)].map(
      (m) => Number(m[1]),
    );
    expect(ys).toEqual([15, 15, 15]);
  });
});

describe("sortAuditFindingsBySeverity", () => {
  it("ranks findings critical -> high -> medium -> low and non-waived before waived without mutating input", () => {
    const input: AuditFinding[] = [
      {
        rule_id: "SEC-PERM-001",
        severity: "low",
        path: "agents/z.md",
        line: 3,
        message: "Wildcard tool hint",
        excerpt: null,
        remediation: "Scope tools",
        waived: false,
      },
      {
        rule_id: "SEC-CMD-001",
        severity: "critical",
        path: "skills/b/SKILL.md",
        line: 10,
        message: "Piped curl",
        excerpt: null,
        remediation: "Remove pipe",
        waived: true,
      },
      {
        rule_id: "SEC-MCP-001",
        severity: "high",
        path: "mcp/a/mcp.json",
        line: 2,
        message: "Unpinned npx",
        excerpt: null,
        remediation: "Pin version",
        waived: false,
      },
      {
        rule_id: "SEC-INJ-001",
        severity: "critical",
        path: "skills/a/SKILL.md",
        line: 4,
        message: "Override prompt",
        excerpt: null,
        remediation: "Remove override",
        waived: false,
      },
      {
        rule_id: "SEC-MCP-002",
        severity: "medium",
        path: "mcp/b/mcp.json",
        line: 5,
        message: "Shell wrapper",
        excerpt: null,
        remediation: "Direct binary",
        waived: false,
      },
    ];
    const snapshot = input.map((f) => ({ ...f }));
    const sorted = sortAuditFindingsBySeverity(input);

    expect(sorted.map((f) => `${f.severity}:${f.waived ? "waived" : "active"}:${f.rule_id}`)).toEqual([
      "critical:active:SEC-INJ-001",
      "critical:waived:SEC-CMD-001",
      "high:active:SEC-MCP-001",
      "medium:active:SEC-MCP-002",
      "low:active:SEC-PERM-001",
    ]);
    expect(sorted).not.toBe(input);
    expect(input).toEqual(snapshot);
  });
});

describe("formatTokenSavings", () => {
  it("computes saved tokens, percentage, and compact display label", () => {
    expect(formatTokenSavings(577, 60)).toEqual({
      savedTokens: 517,
      savingsPct: 90,
      label: "577 → 60 tok (-90%)",
    });
  });

  it("clamps zero or negative savings cleanly", () => {
    expect(formatTokenSavings(0, 0)).toEqual({
      savedTokens: 0,
      savingsPct: 0,
      label: "0 → 0 tok (0%)",
    });
    expect(formatTokenSavings(40, 60)).toEqual({
      savedTokens: 0,
      savingsPct: 0,
      label: "40 → 60 tok (0%)",
    });
  });
});

describe("trustGradeTone", () => {
  it("maps trust grades and numeric scores into ok, warn, and err tones", () => {
    expect(trustGradeTone("A")).toBe("ok");
    expect(trustGradeTone("B")).toBe("ok");
    expect(trustGradeTone("C")).toBe("warn");
    expect(trustGradeTone("D")).toBe("err");
    expect(trustGradeTone("F")).toBe("err");

    expect(trustGradeTone(95)).toBe("ok");
    expect(trustGradeTone(80)).toBe("ok");
    expect(trustGradeTone(75)).toBe("warn");
    expect(trustGradeTone(65)).toBe("err");
    expect(trustGradeTone(40)).toBe("err");
    expect(trustGradeTone(Number.NaN)).toBe("err");
  });
});

describe("resolveOverviewSyncMode", () => {
  const makeOverview = (workspacePath: string, modes: Array<"full" | "lazy">) => ({
    workspacePath,
    doctor: {
      ok: true,
      per_harness: modes.map((sync_mode, idx) => ({
        target: (idx === 0 ? "claude" : "cursor") as "claude" | "cursor",
        present: true,
        sync_mode,
        linked: 1,
        missing: 0,
        dangling: 0,
        foreign: 0,
        copy: 0,
        drifted: 0,
        orphan: 0,
        expected: 1,
      })),
      repairs: [],
      hook_enabled: true,
      warnings: [],
      errors: [],
    },
  });

  it("infers workspace default on load and preserves user toggle across same-workspace refreshes", () => {
    const initial = resolveOverviewSyncMode(
      { syncMode: "full", workspacePath: null, userToggled: false },
      makeOverview("/ws/alpha", ["lazy", "lazy"]),
    );
    expect(initial).toEqual({
      syncMode: "lazy",
      workspacePath: "/ws/alpha",
      userToggled: false,
    });

    // User clicks Full Mode while watcher refreshes `/ws/alpha`.
    const userClickedFull = {
      ...initial,
      syncMode: "full" as const,
      userToggled: true,
    };
    const afterWatcherRefresh = resolveOverviewSyncMode(
      userClickedFull,
      makeOverview("/ws/alpha", ["lazy", "lazy"]),
    );
    expect(afterWatcherRefresh).toEqual(userClickedFull);

    // Switching to another workspace resets userToggled and adopts the new workspace default.
    const switchedWorkspace = resolveOverviewSyncMode(
      afterWatcherRefresh,
      makeOverview("/ws/beta", ["full", "full"]),
    );
    expect(switchedWorkspace).toEqual({
      syncMode: "full",
      workspacePath: "/ws/beta",
      userToggled: false,
    });

    const switchedToLazyWorkspace = resolveOverviewSyncMode(
      { syncMode: "full", workspacePath: "/ws/beta", userToggled: true },
      makeOverview("/ws/gamma", ["lazy"]),
    );
    expect(switchedToLazyWorkspace).toEqual({
      syncMode: "lazy",
      workspacePath: "/ws/gamma",
      userToggled: false,
    });
  });
});
