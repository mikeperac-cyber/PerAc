import test from "node:test";
import assert from "node:assert/strict";
import { results, has, resultFile } from "../evidence.mjs";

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
