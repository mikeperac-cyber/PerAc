import test from "node:test";
import assert from "node:assert/strict";
import { coverage, results, has, resultFile } from "../evidence.mjs";

test("resultFile names the task and the day", () => {
  const file = resultFile("librarian-find", "2026-12-02");
  assert.match(file, /evals[\\/]results[\\/]librarian-find-2026-12-02\.md$/);
});

test("results() returns parsed entries, one per recorded file", () => {
  for (const result of results()) {
    assert.ok(result.task, "a result names its task");
    assert.match(result.file, /^evals\/results\/.+\.md$/);
  }
});

test("an asset with no result has no evidence", () => {
  assert.equal(has("skill", "no-such-asset-in-this-workspace"), false);
});

test("coverage gives every skill and agent one state", () => {
  const rows = coverage();
  assert.ok(rows.length > 0);
  for (const row of rows) {
    assert.ok(["result", "task", "waiver", "none"].includes(row.state), row.path);
    assert.ok(row.key.startsWith("skills/") || row.key.startsWith("agents/"), row.key);
  }
  const librarian = rows.find((row) => row.name === "librarian" && row.type === "skill");
  assert.equal(librarian?.state, "result", "librarian has a recorded result");
});
