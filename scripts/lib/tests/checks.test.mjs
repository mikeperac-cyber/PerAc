import test from "node:test";
import assert from "node:assert/strict";
import * as checks from "../checks.mjs";

test("findings() reports the workspace as data", () => {
  const result = checks.findings();
  assert.equal(typeof result.assets, "number");
  assert.ok(result.assets > 0);
  for (const key of ["problems", "warnings", "notes"]) {
    assert.ok(Array.isArray(result[key]), `${key} is an array`);
  }
  assert.deepEqual(result.problems, [], "the shipped workspace passes every rule");
});

test("review() pairs every message with its rule, without changing the strings", () => {
  const found = checks.review();
  assert.deepEqual(found.problems, checks.findings().problems);
  assert.deepEqual(found.warnings, checks.findings().warnings);
  assert.deepEqual(found.notes, checks.findings().notes);
  assert.equal(found.details.length, found.problems.length + found.warnings.length + found.notes.length);
  for (const item of found.details) {
    assert.ok(item.rule, "a detail names the rule");
    assert.ok(["problem", "warning", "note"].includes(item.severity));
    assert.ok(
      found.problems.includes(item.message) || found.warnings.includes(item.message) || found.notes.includes(item.message),
      "the detail repeats a message the command prints",
    );
  }
});
