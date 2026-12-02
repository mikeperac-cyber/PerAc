#!/usr/bin/env node
// Scaffold a new skill, agent, MCP server or plugin from its _template.
//
//   node scripts/new.mjs skill pdf-tools --description "Use when extracting tables."
//   node scripts/new.mjs agent release-notes
//   node scripts/new.mjs mcp notes
//   node scripts/new.mjs plugin content-ops
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const flag = (name) => {
  const i = args.indexOf(name);
  return i === -1 ? undefined : args[i + 1];
};
const positionals = args.filter((a, i) => !a.startsWith("--") && !(i > 0 && args[i - 1]?.startsWith("--")));
const [type, name] = positionals;

const TYPES = {
  skill: { dir: "skills", template: "skills/_template" },
  agent: { dir: "agents", template: "agents/_template.md" },
  mcp: { dir: "mcp", template: "mcp/_template" },
  plugin: { dir: "plugins", template: "plugins/_template" },
};

const fail = (message) => {
  console.error(`error: ${message}`);
  process.exit(1);
};

if (!type || !name) {
  fail("usage: node scripts/new.mjs <skill|agent|mcp|plugin> <name> [--description \"…\"]");
}
if (!TYPES[type]) fail(`unknown type "${type}" — expected one of ${Object.keys(TYPES).join(", ")}`);
if (!/^[a-z0-9][a-z0-9-]*$/.test(name)) fail(`name "${name}" must be lowercase letters, digits and hyphens`);

const { dir, template } = TYPES[type];
const description = flag("--description") ?? "TODO: one sentence on what this is and when to use it.";
const target = type === "agent" ? path.join(root, dir, `${name}.md`) : path.join(root, dir, name);

if (fs.existsSync(target)) fail(`${path.relative(root, target)} already exists`);

fs.mkdirSync(path.dirname(target), { recursive: true });
const source = path.join(root, template);
if (fs.statSync(source).isDirectory()) {
  fs.cpSync(source, target, { recursive: true });
} else {
  fs.copyFileSync(source, target);
}

const replaceIn = (file, pairs) => {
  const original = fs.readFileSync(file, "utf8");
  const next = pairs.reduce((text, [from, to]) => text.split(from).join(to), original);
  fs.writeFileSync(file, next);
};

if (type === "skill") {
  replaceIn(path.join(target, "SKILL.md"), [
    ["name: _template", `name: ${name}`],
    [
      "description: Use when <the situation that should trigger this skill>. <One more sentence on what it produces.>",
      `description: ${description}`,
    ],
  ]);
}
if (type === "agent") replaceIn(target, [["name: _template", `name: ${name}`], ["description: Use when <the situation that should hand work to this agent>. <What it returns.>", `description: ${description}`]]);
if (type === "mcp") {
  replaceIn(path.join(target, "package.json"), [["\"mcp-template\"", `"mcp-${name}"`], ["\"description\": \"Minimal MCP server template: one echo tool over stdio.\"", `"description": ${JSON.stringify(description)}`]]);
  replaceIn(path.join(target, "src/index.ts"), [["const SERVER_NAME = \"mcp-template\";", `const SERVER_NAME = "mcp-${name}";`]]);
  replaceIn(path.join(target, "README.md"), [["# mcp-template", `# mcp-${name}`]]);
}
if (type === "plugin") {
  replaceIn(path.join(target, "plugin.json"), [["\"name\": \"_template\"", `"name": "${name}"`], ["\"description\": \"Bundle of skills, agents and MCP servers that belong together.\"", `"description": ${JSON.stringify(description)}`]]);
  replaceIn(path.join(target, "README.md"), [["# Plugin: _template", `# Plugin: ${name}`]]);
}

// Append the INDEX row so the catalogue stays complete without hand-editing.
const indexPath = path.join(root, "INDEX.md");
const relative = path.relative(root, target).split(path.sep).join("/");
const row = `| ${type} | ${name} | ${relative} | ${description.replace(/\|/g, "\\|")} | claude |`;
fs.appendFileSync(indexPath, `${row}\n`);

console.log(`created ${relative}`);
console.log(`updated INDEX.md`);
if (type === "mcp") console.log(`next: cd ${relative} && bun install && bun run check`);
if (type !== "mcp") console.log(`next: edit ${relative}${type === "agent" ? "" : "/SKILL.md"}, then run node scripts/check.mjs`);
