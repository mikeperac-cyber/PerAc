import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { withoutFrontmatter, collect, render, write, TARGETS } from "../export.mjs";

const items = [
  { type: "skill", name: "simplify", description: "Use when code is\ntangled.", body: "# Simplify\n\nDo it." },
  { type: "agent", name: "asset-auditor", description: "Use when auditing.", body: "# Role" },
];

test("withoutFrontmatter strips only the leading block", () => {
  assert.equal(withoutFrontmatter("---\nname: x\n---\n\n# Body\n\n---\nkept\n"), "# Body\n\n---\nkept");
  assert.equal(withoutFrontmatter("no frontmatter"), "no frontmatter");
});

test("cursor gets one rule per asset, chosen by its one-line description", () => {
  const files = render("cursor", items);
  assert.deepEqual(files.map((file) => file.file), [".cursor/rules/simplify.mdc", ".cursor/rules/asset-auditor.mdc"]);
  assert.match(files[0].content, /^---\ndescription: "Use when code is tangled\."\nglobs:\nalwaysApply: false\n---\n\n# Simplify/);
});

test("cursor quotes descriptions with colons and disambiguates colliding skill/agent names", () => {
  const mixed = [
    { type: "skill", name: "audit", description: "Use when checking: rules, links.", body: "# Skill" },
    { type: "agent", name: "audit", description: "Use when auditing.", body: "# Agent" },
  ];
  const files = render("cursor", mixed);
  assert.deepEqual(files.map((file) => file.file), [".cursor/rules/skill-audit.mdc", ".cursor/rules/agent-audit.mdc"]);
  assert.match(files[0].content, /^---\ndescription: "Use when checking: rules, links\."/);
});

test("agents-md and gemini write one file with every asset inline", () => {
  for (const [target, file] of [["agents-md", "AGENTS.md"], ["gemini", "GEMINI.md"]]) {
    const [only, ...rest] = render(target, items);
    assert.equal(only.file, file);
    assert.equal(rest.length, 0);
    assert.match(only.content, /- \*\*simplify\*\* \(skill\) — Use when code is tangled\./);
    assert.match(only.content, /^## asset-auditor$/m);
    assert.match(only.content, /Do it\./);
  }
});

test("an unknown target is an error that names the real ones", () => {
  assert.throws(() => render("vim", items), (error) => Object.keys(TARGETS).every((name) => error.message.includes(name)));
});

test("collect leaves out deprecated assets and honours a profile", () => {
  const everything = collect();
  assert.ok(everything.length > 0);
  for (const item of everything) assert.ok(item.body.length > 0, `${item.name} has a body`);
  const web = collect({ profile: "web" });
  assert.ok(web.length <= everything.length);
  assert.throws(() => collect({ profile: "no-such-profile" }), /no profile/);
});

test("write creates nested directories and returns what it wrote", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-export-"));
  try {
    const written = write(dir, render("cursor", items));
    assert.equal(written.length, 2);
    assert.ok(fs.existsSync(path.join(dir, ".cursor", "rules", "simplify.mdc")));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
