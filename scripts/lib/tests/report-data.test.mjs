import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { diffSnapshots, mentions, snapshot } from "../report-data.mjs";
import * as index from "../index.mjs";
import * as catalog from "../catalog.mjs";
import * as evidence from "../evidence.mjs";
import { findings } from "../checks.mjs";

test("snapshot() draws on the same data the commands print", () => {
  const data = snapshot();
  const report = findings();
  assert.equal(data.stats.assets, report.assets);
  assert.equal(data.stats.problems, report.problems.length);
  assert.equal(data.catalogue.length, index.rows().length);
  assert.equal(data.evals.length, evidence.results().length);
  // Coverage has to count the tasks nobody recorded yet, not just the results.
  assert.equal(data.evalTasks, evidence.tasks().length);
  assert.deepEqual(data.evalsUnrecorded, evidence.tasksWithoutResults());
  for (const row of data.catalogue) {
    assert.ok(row.type && row.name && row.path, "a catalogue row names its asset");
    assert.ok(index.STATUSES.includes(row.status), `known status for ${row.path}`);
    assert.equal(row.lastMentioned, null, "no transcript scan unless asked");
  }
  assert.equal(data.pipeline.end, "skills/release-notes");
});

test("every finding carries the rule that produced it", () => {
  const data = snapshot();
  assert.equal(data.findings.details.length, data.findings.problems.length + data.findings.warnings.length + data.findings.notes.length);
  for (const item of data.findings.details) {
    assert.ok(item.rule, "a detail names a rule");
    assert.ok(["problem", "warning", "note"].includes(item.severity));
    assert.equal(typeof item.message, "string");
  }
});

test("coverage classifies every skill and agent, and the counts add up", () => {
  const data = snapshot();
  // Coverage is about assets that exist; a stale INDEX row is a different finding.
  const real = catalog.names("skill").length + catalog.names("agent").length;
  assert.equal(data.coverage.length, real);
  for (const item of data.coverage) {
    assert.ok(["result", "task", "waiver", "none"].includes(item.state), item.path);
    assert.ok(item.path.startsWith("skills/") || item.path.startsWith("agents/"), item.path);
  }
});

test("the snapshot names stale evidence and the window it expired on", () => {
  const data = snapshot();
  assert.equal(data.evidenceStale.days, evidence.STALE_DAYS);
  assert.ok(Array.isArray(data.evidenceStale.rows));
  for (const item of data.coverage) {
    assert.equal(typeof item.stale, "boolean", item.path);
    assert.ok(item.lastResult === null || /^\d{4}-\d{2}-\d{2}$/.test(item.lastResult), String(item.lastResult));
  }
  for (const row of data.evidenceStale.rows) {
    assert.notEqual(data.coverage.find((item) => item.path === row.path)?.state, "result", "a stale result is not coverage");
  }
});

test("an expired result is named in the snapshot and stops counting as coverage", () => {
  const data = snapshot({ now: Date.parse("2030-01-01T00:00:00Z") });
  const librarian = data.coverage.find((item) => item.path === "skills/librarian");
  assert.equal(librarian?.state, "task", "the task takes over from the expired result");
  assert.equal(librarian?.stale, true);
  assert.deepEqual(
    data.evidenceStale.rows.find((row) => row.path === "skills/librarian"),
    { path: "skills/librarian", last: "2026-12-03" },
  );
  assert.equal(data.evidenceStale.days, evidence.STALE_DAYS);
  for (const row of data.evidenceStale.rows) {
    assert.notEqual(data.coverage.find((item) => item.path === row.path)?.state, "result");
  }
});

test("the context budget prices the descriptions the harness carries", () => {
  const data = snapshot();
  assert.ok(data.budget.assets > 0);
  assert.ok(data.budget.tokens > 0);
  assert.ok(data.budget.top.length <= 5);
  for (let i = 1; i < data.budget.top.length; i += 1) {
    assert.ok(data.budget.top[i - 1].tokens >= data.budget.top[i].tokens, "largest first");
  }
});

test("machine state is opt-in: no usage map, no staleness; no links, no link health", () => {
  const data = snapshot();
  assert.equal(data.stale, null);
  assert.equal(data.links, null);
  for (const row of data.catalogue) assert.equal(row.lastMentioned, null);
});

test("a usage map fills last-mentioned and the dead-weight window", () => {
  const data = snapshot({ mentioned: new Map([["skill:code-review", { count: 7, last: "2026-01-01" }]]) });
  const row = data.catalogue.find((entry) => entry.path === "skills/code-review");
  assert.equal(row?.lastMentioned, "2026-01-01");
  assert.ok(data.stale, "the window is only drawn next to a usage map");
  assert.ok(data.stale.rows.some((item) => item.path === "skills/code-review"), "an old last use is stale");
  assert.ok(data.stale.rows.some((item) => item.path !== "skills/code-review" && item.last === null), "never mentioned is stale");
});

test("mentions() reads a fixture, and the snapshot draws last-mentioned and dead weight from it", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-report-data-"));
  const recent = new Date(Date.now() - 5 * 86_400_000).toISOString();
  const day = recent.slice(0, 10);
  const call = (time, skill) =>
    JSON.stringify({ timestamp: time, type: "assistant", message: { content: [{ type: "tool_use", name: "Skill", input: { skill } }] } });
  fs.writeFileSync(path.join(dir, "session.jsonl"), [call(recent, "release-notes"), call("2020-01-01T00:00:00Z", "simplify"), ""].join("\n"));
  try {
    const looked = mentions({ source: "claude", roots: { claude: dir } });
    assert.deepEqual(looked.get("skill:release-notes"), { count: 1, last: day });
    assert.deepEqual(looked.get("skill:simplify"), { count: 1, last: "2020-01-01" });

    const data = snapshot({ mentioned: looked });
    const used = data.catalogue.find((row) => row.path === "skills/release-notes");
    const old = data.catalogue.find((row) => row.path === "skills/simplify");
    assert.equal(used?.lastMentioned, day);
    assert.equal(old?.lastMentioned, "2020-01-01");
    assert.ok(data.stale, "the panel is drawn next to the map");
    assert.equal(data.stale.rows.some((item) => item.path === "skills/release-notes"), false, "a recent mention is not dead weight");
    assert.ok(data.stale.rows.some((item) => item.path === "skills/simplify" && item.count === 1));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("diffSnapshots counts deltas and names what moved", () => {
  const previous = {
    stats: { assets: 2 },
    findings: { problems: ["a: bad"], warnings: [], notes: [], details: [{ rule: "x", severity: "problem", message: "a: bad" }] },
    evalTasks: 1,
    evals: [],
    coverage: [{ state: "none" }, { state: "waiver" }],
    catalogue: [{ path: "skills/a" }, { path: "skills/b" }],
  };
  const current = {
    stats: { assets: 3 },
    findings: { problems: [], warnings: ["b: slow"], notes: [], details: [{ rule: "y", severity: "warning", message: "b: slow" }] },
    evalTasks: 2,
    evals: [{ task: "t" }],
    coverage: [{ state: "result" }, { state: "waiver" }],
    catalogue: [{ path: "skills/a" }, { path: "skills/c" }],
  };
  const diff = diffSnapshots(previous, current);
  assert.equal(diff.assets, 1);
  assert.equal(diff.problems, -1);
  assert.equal(diff.warnings, 1);
  assert.equal(diff.evals, 1);
  assert.equal(diff.evalTasks, 1);
  assert.equal(diff.unaccounted, -1);
  assert.deepEqual(diff.newAssets, ["skills/c"]);
  assert.deepEqual(diff.removedAssets, ["skills/b"]);
  assert.deepEqual(diff.newFindings, ["b: slow"]);
  assert.deepEqual(diff.resolvedFindings, ["a: bad"]);
});

test("a baseline missing a field does not crash the diff", () => {
  const diff = diffSnapshots({}, { stats: { assets: 1 } });
  assert.equal(diff.assets, 1);
  assert.deepEqual(diff.newAssets, []);
});
