import test from "node:test";
import assert from "node:assert/strict";
import { verdict, scorecard, profilesNaming, ACTIONS } from "../prune.mjs";
import { names } from "../catalog.mjs";

const base = { status: "active", recent: false, hasResult: false, profiles: [] };

test("verdict covers every combination of use, evidence and profile membership", () => {
  const cases = [
    [{ recent: true }, "keep"],
    [{ recent: true, status: "trial" }, "promote"],
    [{ hasResult: true }, "narrow"],
    [{ profiles: ["build"] }, "unlink"],
    [{}, "deprecate"],
    [{ status: "trial" }, "deprecate"],
    [{ status: "deprecated" }, "retired"],
    [{ status: "deprecated", recent: true }, "revive"],
    // evidence beats a profile: a tested asset that never loads is a routing problem
    [{ hasResult: true, profiles: ["build"] }, "narrow"],
  ];
  for (const [change, expected] of cases) {
    assert.equal(verdict({ ...base, ...change }).verdict, expected, JSON.stringify(change));
  }
});

test("only deprecate and promote may be written, and nothing a profile still selects", () => {
  assert.deepEqual(ACTIONS, { deprecate: "deprecated", promote: "active" });
  assert.equal(ACTIONS[verdict({ ...base, profiles: ["build"] }).verdict], undefined);
});

test("scorecard turns usage rows into one card per skill and agent", () => {
  const now = Date.parse("2026-12-06T00:00:00Z");
  const day = 86_400_000;
  const usage = [
    { type: "skill", name: "code-review", count: 4, first: now - 3 * day, last: now - 3 * day },
    { type: "skill", name: "simplify", count: 1, first: now - 200 * day, last: now - 200 * day },
  ];
  const cards = scorecard(usage, { staleDays: 90, now });
  const get = (name) => cards.find((card) => card.name === name);
  assert.equal(get("code-review").verdict, "keep");
  assert.equal(get("code-review").hits, 4);
  assert.notEqual(get("simplify").verdict, "keep", "a use 200 days ago is outside a 90 day window");
  assert.equal(scorecard(usage, { staleDays: 0, now }).find((card) => card.name === "simplify").verdict, "keep");
  assert.equal(cards.length, names("skill").length + names("agent").length, "every skill and agent is scored");
  for (const card of cards) assert.ok(["skill", "agent"].includes(card.type), card.path);
});

test("profilesNaming ignores a profile that selects everything with *", () => {
  const profiles = profilesNaming("skill", "code-review");
  assert.ok(profiles.includes("build"));
  assert.ok(!profiles.includes("all"));
});
