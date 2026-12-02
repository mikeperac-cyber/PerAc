import test from "node:test";
import assert from "node:assert/strict";
import { TYPES, types, names, exists, describe, resolve, pathOf, assets } from "../catalog.mjs";

test("knows the four asset types and their index paths", () => {
  assert.deepEqual(types, ["skill", "agent", "mcp", "plugin"]);
  assert.equal(pathOf("skill", "librarian"), "skills/librarian");
  assert.equal(pathOf("agent", "critic"), "agents/critic.md");
  assert.equal(pathOf("mcp", "notes"), "mcp/notes");
  assert.equal(pathOf("plugin", "content"), "plugins/content");
  assert.equal(pathOf("nope", "x"), null);
  assert.equal(TYPES.skill.entry("librarian"), "skills/librarian/SKILL.md");
});

test("exists() checks the entry file, not the folder", () => {
  assert.equal(exists("skill", "librarian"), true);
  assert.equal(exists("skill", "not-a-skill"), false);
  assert.equal(exists("agent", "not-an-agent"), false);
  assert.equal(exists("nope", "librarian"), false);
});

test("names() lists real assets and skips templates", () => {
  const skills = names("skill");
  assert.ok(skills.includes("librarian"));
  assert.ok(!skills.includes("_template"));
  assert.ok(!skills.includes("README.md"));
});

test("descriptions come from the asset's own frontmatter or manifest", () => {
  assert.match(describe("skill", "librarian"), /^Use when/);
  assert.equal(describe("skill", "not-a-skill"), "");
});

test("resolve() bundles path and description, or nothing", () => {
  const entry = resolve("skill", "librarian");
  assert.equal(entry.path, "skills/librarian");
  assert.match(entry.description, /Use when/);
  assert.equal(resolve("skill", "not-a-skill"), null);
});

test("assets() flattens only real assets", () => {
  const all = assets();
  assert.ok(all.some((asset) => asset.path === "skills/librarian"));
  assert.ok(all.every((asset) => !asset.name.startsWith("_")));
});
