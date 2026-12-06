#!/usr/bin/env node
// Scaffold a new skill, agent, MCP server or plugin from its _template.
//
//   node scripts/new.mjs skill pdf-tools --description "Use when extracting tables."
//   node scripts/new.mjs agent release-notes
//   node scripts/new.mjs mcp notes
//   node scripts/new.mjs plugin content-ops
import fs from "node:fs";
import path from "node:path";
import { root, rel } from "./lib/workspace.mjs";
import { pathOf } from "./lib/catalog.mjs";
import * as catalogueIndex from "./lib/index.mjs";
import { parseOrExit } from "./lib/cli.mjs";

const SPEC = {
  name: "scripts/new.mjs",
  summary: "Scaffold an asset from its _template and add the INDEX.md row.",
  options: { description: { label: "<sentence>" } },
  names: ["type", "name"],
  min: 2,
  max: 2,
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const [type, name] = args.positionals;

const TEMPLATES = {
  skill: { dir: "skills", template: "skills/_template" },
  agent: { dir: "agents", template: "agents/_template.md" },
  mcp: { dir: "mcp", template: "mcp/_template" },
  plugin: { dir: "plugins", template: "plugins/_template" },
};

const fail = (message) => {
  console.error(`error: ${message}`);
  process.exit(1);
};

const template = TEMPLATES[type];
if (!template) fail(`unknown type "${type}" — expected one of ${Object.keys(TEMPLATES).join(", ")}`);
if (!/^[a-z0-9][a-z0-9-]*$/.test(name)) fail(`name "${name}" must be lowercase letters, digits and hyphens`);

const description = args.options.description ?? "TODO: one sentence on what this is and when to use it.";
const assetPath = pathOf(type, name);
const target = path.join(root, assetPath);

if (fs.existsSync(target)) fail(`${assetPath} already exists`);

fs.mkdirSync(path.dirname(target), { recursive: true });
const source = path.join(root, template.template);
if (fs.statSync(source).isDirectory()) {
  // A template that has been built locally carries node_modules/ and dist/; copying them
  // would hand the new asset someone else's build output.
  const generated = new Set(["node_modules", "dist"]);
  fs.cpSync(source, target, {
    recursive: true,
    filter: (entry) => !path.relative(source, entry).split(path.sep).some((part) => generated.has(part)),
  });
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
if (type === "agent") {
  replaceIn(target, [
    ["name: _template", `name: ${name}`],
    [
      "description: Use when <the situation that should hand work to this agent>. <What it returns.>",
      `description: ${description}`,
    ],
  ]);
}
if (type === "mcp") {
  replaceIn(path.join(target, "package.json"), [
    ["\"mcp-template\"", `"mcp-${name}"`],
    ["\"description\": \"Minimal MCP server template: one echo tool over stdio.\"", `"description": ${JSON.stringify(description)}`],
  ]);
  replaceIn(path.join(target, "src/index.ts"), [["const SERVER_NAME = \"mcp-template\";", `const SERVER_NAME = "mcp-${name}";`]]);
  replaceIn(path.join(target, "README.md"), [["# mcp-template", `# mcp-${name}`]]);
}
if (type === "plugin") {
  replaceIn(path.join(target, "plugin.json"), [
    ["\"name\": \"_template\"", `"name": "${name}"`],
    ["\"description\": \"Bundle of skills, agents and MCP servers that belong together.\"", `"description": ${JSON.stringify(description)}`],
  ]);
  replaceIn(path.join(target, "README.md"), [["# Plugin: _template", `# Plugin: ${name}`]]);
}

// Append the INDEX row so the catalogue stays complete without hand-editing.
catalogueIndex.appendRow({ type, name, path: assetPath, description });

console.log(`created ${rel(target)}`);
console.log(`updated INDEX.md`);
if (type === "mcp") console.log(`next: cd ${assetPath} && bun install && bun run check`);
if (type !== "mcp") console.log(`next: edit ${rel(type === "agent" ? target : path.join(target, "SKILL.md"))}, then run node scripts/check.mjs`);
