import test from "node:test";
import assert from "node:assert/strict";
import { names } from "../catalog.mjs";
import { select, unknown, available } from "../profiles.mjs";

test("selects one asset by name", () => {
  assert.deepEqual(select({ skills: ["librarian"] }, "skill"), ["librarian"]);
});

test("\"*\" selects everything the catalogue knows", () => {
  assert.equal(select({ skills: ["*"] }, "skill").length, names("skill").length);
});

test("an unlisted type selects nothing, and mcp uses its own key", () => {
  assert.deepEqual(select({}, "skill"), []);
  assert.deepEqual(select({ skills: ["*"], mcp: [] }, "mcp"), []);
});

test("unknown() reports references that do not resolve", () => {
  assert.deepEqual(unknown({ skills: ["librarian"] }), []);
  assert.deepEqual(unknown({ skills: ["librarian", "nope"] }), ['skills entry "nope" does not exist']);
  assert.deepEqual(unknown({ skills: "librarian" }), ["skills must be an array"]);
});

test("available() lists the profiles in the repo", () => {
  const all = available();
  assert.ok(all.includes("all"));
  assert.ok(all.includes("web"));
});
