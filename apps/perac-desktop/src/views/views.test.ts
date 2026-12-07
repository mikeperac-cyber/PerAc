import { describe, expect, it } from "vitest";
import type { ConfusionPair, PruneCard } from "../api";
import {
  countActionableDeprecations,
  createSingleFlightRunner,
  formatOllamaError,
  groupPruneCards,
  isPruneScanStale,
  sortConfusionPairs,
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
