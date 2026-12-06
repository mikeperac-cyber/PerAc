// The commands added for routing, cost, mining, export, flow and history, run as a user
// would run them: arguments in, an exit status and (where it exists) JSON out.
import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const run = (...args) => spawnSync(process.execPath, args, { cwd: repo, encoding: "utf8" });
const json = (result) => JSON.parse(result.stdout);

test("every new command is reachable through bin/perac", () => {
  const listed = run("bin/perac", "--list").stdout;
  for (const name of ["route", "budget", "suggest", "prune", "find", "changelog", "export", "flow"]) {
    assert.match(listed, new RegExp(`\\b${name}\\s+node scripts/${name}\\.mjs`), name);
  }
});

test("find ranks the catalogue and says so when nothing matches", () => {
  const found = json(run("scripts/find.mjs", "release", "notes", "--limit", "1", "--json"));
  assert.equal(found.hits[0].path, "skills/release-notes");
  assert.deepEqual(json(run("scripts/find.mjs", "zzqqxx", "--json")).hits, []);
  assert.equal(run("scripts/find.mjs", "x", "--limit", "0").status, 2);
});

test("route validates its cases and scores the offline router", () => {
  assert.equal(run("scripts/route.mjs", "--check").status, 0);
  const report = json(run("scripts/route.mjs", "--json"));
  assert.equal(report.total, report.results.length);
  assert.ok(report.total > 0 && report.accuracy >= 0 && report.accuracy <= 1);
  assert.equal(run("scripts/route.mjs", "--min", "1.5").status, 2);
  assert.equal(run("scripts/route.mjs", "--min", "1.0").status, report.accuracy === 1 ? 0 : 1, "--min gates on the accuracy");
});

test("budget reports a total, gates on --max, and refuses a bad profile", () => {
  const report = json(run("scripts/budget.mjs", "--json"));
  assert.ok(report.tokens > 0);
  assert.equal(report.tokens, report.assets.filter((a) => a.status !== "deprecated").reduce((sum, a) => sum + a.tokens, 0));
  assert.equal(run("scripts/budget.mjs", "--max", "1").status, 1);
  assert.equal(run("scripts/budget.mjs", "--max", "999999").status, 0);
  assert.equal(run("scripts/budget.mjs", "--profile", "no-such").status, 1);
  assert.equal(run("scripts/budget.mjs", "--threshold", "2").status, 2);
});

test("changelog lists commits as JSON and refuses an unknown ref or asset", () => {
  const report = json(run("scripts/changelog.mjs", "code-review", "--limit", "2", "--json"));
  assert.equal(report.assets[0].asset, "skills/code-review");
  assert.ok(report.assets[0].commits.length <= 2);
  assert.equal(run("scripts/changelog.mjs", "--since", "no-such-ref").status, 1);
  assert.equal(run("scripts/changelog.mjs", "no-such-asset").status, 1);
});

test("export writes a harness's files into --out and leaves the repo alone", () => {
  const out = fs.mkdtempSync(path.join(os.tmpdir(), "perac-export-cli-"));
  try {
    const result = run("scripts/export.mjs", "cursor", "--out", out);
    assert.equal(result.status, 0, result.stderr);
    assert.ok(fs.existsSync(path.join(out, ".cursor", "rules", "code-review.mdc")));
    assert.equal(run("scripts/export.mjs", "vim").status, 1);
  } finally {
    fs.rmSync(out, { recursive: true, force: true });
  }
});

test("flow scaffolds a run, tracks it, and will not overwrite one", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-flow-cli-"));
  try {
    assert.equal(run("scripts/flow.mjs", "new", "demo", "--dir", dir).status, 0);
    const status = json(run("scripts/flow.mjs", "status", "demo", "--dir", dir, "--json"));
    assert.equal(status.steps[0].skill, "problem-frame");
    assert.equal(status.next, status.steps[0].file);
    assert.equal(run("scripts/flow.mjs", "new", "demo", "--dir", dir).status, 1);
    assert.equal(run("scripts/flow.mjs", "new", "Bad Name", "--dir", dir).status, 2);
    assert.equal(run("scripts/flow.mjs", "status", "ghost", "--dir", dir).status, 1);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("suggest and prune read the home transcripts or say they cannot", () => {
  // Machines differ: a CI runner has no transcripts. Either way the command must be
  // truthful — mined JSON, or an explicit "nothing to mine" — and never crash.
  const suggest = run("scripts/suggest.mjs", "--json");
  assert.equal(suggest.status, 0, suggest.stderr);
  assert.ok(suggest.stdout.trim().startsWith("{") || /no Claude transcripts/.test(suggest.stdout));
  const prune = run("scripts/prune.mjs", "--json");
  assert.ok(prune.status === 0 || /no transcripts found/.test(prune.stderr), prune.stderr);
  assert.equal(run("scripts/prune.mjs", "--stale", "30x").status, 2);
  assert.equal(run("scripts/suggest.mjs", "--min", "0").status, 2);
});
