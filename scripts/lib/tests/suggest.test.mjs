import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { promptsIn, keyOf, cluster, annotate, collect } from "../suggest.mjs";

const line = (message, extra = {}) => JSON.stringify({ type: "user", ...extra, message });
const typed = (content, extra) => line({ role: "user", content }, extra);

test("promptsIn reads what a person typed and nothing else", () => {
  const buffer = Buffer.from(
    [
      typed("fix the flaky checkout test please"),
      typed("a delegated brief from another agent", { isSidechain: true }),
      line({ role: "user", content: [{ type: "tool_result", content: "x" }] }),
      typed("<system-reminder>injected by the harness</system-reminder>"),
      typed("short"),
      typed("write the release notes for \"v2\"\nwith the upgrade steps"),
      JSON.stringify({ type: "assistant", message: { role: "assistant", content: "I will do that now" } }),
    ].join("\n"),
  );
  assert.deepEqual(promptsIn(buffer), ["fix the flaky checkout test please", 'write the release notes for "v2" with the upgrade steps']);
});

test("promptsIn keeps the opening of a prompt longer than its window", () => {
  const long = `summarise the migration plan ${"and more ".repeat(200)}`;
  const [first] = promptsIn(Buffer.from(typed(long)));
  assert.ok(first.startsWith("summarise the migration plan and more"));
  assert.ok(first.length < long.length);
});

test("keyOf is the first two content words, or null", () => {
  assert.equal(keyOf("Please write the release notes"), "please write");
  assert.equal(keyOf("merge to master"), "merge master");
  assert.equal(keyOf("ok"), null);
});

test("cluster counts recurring groups and drops the rare ones", () => {
  const prompts = ["merge to master", "merge to main now", "merge into master", "merge master branch", "paint the fence"];
  const groups = cluster(prompts, { minCount: 2 });
  assert.deepEqual(groups.map((group) => [group.key, group.count]), [["merge master", 3]]);
  assert.equal(groups[0].example, "merge to master");
});

test("annotate marks a group covered only when an asset really matches", () => {
  const rows = [{ path: "skills/release-notes", name: "release-notes", description: "Use when shipping release notes." }];
  const [covered, gap] = annotate(
    [{ key: "release notes", count: 5, example: "" }, { key: "merge master", count: 9, example: "" }],
    rows,
  );
  assert.equal(covered.coveredBy, "skills/release-notes");
  assert.equal(gap.coveredBy, null);
});

test("collect walks fixture transcripts instead of the real home directory", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-suggest-"));
  try {
    fs.mkdirSync(path.join(dir, "project"));
    fs.writeFileSync(path.join(dir, "project", "a.jsonl"), `${typed("rebase the branch onto main")}\n`);
    const { files, prompts } = collect({ source: "claude", roots: { claude: dir } });
    assert.equal(files, 1);
    assert.deepEqual(prompts, ["rebase the branch onto main"]);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
