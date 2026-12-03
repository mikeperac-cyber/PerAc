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
