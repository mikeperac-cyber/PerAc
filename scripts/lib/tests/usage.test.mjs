import test from "node:test";
import assert from "node:assert/strict";
import { scan } from "../usage.mjs";

test("scan() returns the transcript walk as data", () => {
  const result = scan({ days: 0, source: "all" });
  assert.equal(typeof result.files, "number");
  assert.equal(typeof result.lines, "number");
  assert.ok(Array.isArray(result.rows));
  for (const row of result.rows) {
    assert.ok(["skill", "agent"].includes(row.type));
    assert.ok(row.count > 0);
  }
});
