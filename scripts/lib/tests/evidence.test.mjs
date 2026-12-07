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
    assert.match(row.path, /^(skills\/|agents\/)/);
  }
  const librarian = rows.find((row) => row.path === "skills/librarian");
  assert.equal(librarian?.state, "result", "librarian has a recorded result");
  assert.equal(librarian.stale, false);
});

test("a result stops counting as evidence once the window has passed", () => {
  const later = Date.parse("2030-01-01T00:00:00Z");
  const rows = coverage({ now: later });
  const librarian = rows.find((row) => row.path === "skills/librarian");
  // The task is still evidence; the recorded result is named as stale instead.
  assert.equal(librarian?.state, "task");
  assert.equal(librarian?.stale, true);
  assert.equal(librarian?.lastResult, "2026-12-03");

  // days: 0 is no window at all, the same meaning usage gives it.
  const open = coverage({ now: later, days: 0 });
  assert.equal(open.find((row) => row.path === "skills/librarian")?.state, "result");
  assert.equal(open.some((row) => row.stale), false);
});
