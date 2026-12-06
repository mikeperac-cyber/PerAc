import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const run = (...args) => spawnSync(process.execPath, args, { cwd: repo, encoding: "utf8" });

test("graph renders the chain in every format", () => {
  const json = run("scripts/graph.mjs", "--json");
  assert.equal(json.status, 0, json.stderr);
  const data = JSON.parse(json.stdout);
  assert.equal(data.end, "release-notes");
  assert.equal(data.steps[0].skill, "problem-frame");
  assert.deepEqual(data.problems, []);
  // Side feeds are the reason `edges` exists: the longest walk leaves them out.
  assert.ok(data.edges.length > data.steps.length);
  assert.ok(data.edges.some((edge) => edge.from === "ui-design" && edge.to === "implementation-plan"));

  const mermaid = run("scripts/graph.mjs", "--mermaid");
  assert.match(mermaid.stdout, /^flowchart LR/);
  assert.match(mermaid.stdout, /problem_frame\["problem-frame"\] --> idea_diverge/);

  const dot = run("scripts/graph.mjs", "--dot");
  assert.match(dot.stdout, /^digraph pipeline \{/);
  assert.match(dot.stdout, /"problem-frame" -> "idea-diverge";/);
});

test("graph refuses two formats at once", () => {
  const conflict = run("scripts/graph.mjs", "--mermaid", "--dot");
  assert.equal(conflict.status, 2);
  assert.match(conflict.stderr, /choose one format/);
});
