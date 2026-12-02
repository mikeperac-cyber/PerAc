#!/usr/bin/env node
// Eval tasks describe one prompt, the asset under test, and the pass criteria. This
// script validates them and prints a run sheet; it never calls a model itself.
//
//   node scripts/evals.mjs                 # list tasks
//   node scripts/evals.mjs --check          # fail on a bad reference
//   node scripts/evals.mjs sheet <task>     # print how to run one by hand
import fs from "node:fs";
import path from "node:path";
import { root, rel, frontmatter } from "./lib/workspace.mjs";
import { exists } from "./lib/catalog.mjs";
import { parseOrExit } from "./lib/cli.mjs";

const SPEC = {
  name: "scripts/evals.mjs",
  summary: "List, validate and explain eval tasks. Never calls a model.",
  flags: ["check"],
  names: ["command", "task"],
  max: 2,
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const [command, wanted] = args.positionals;
const check = args.flags.check;

const tasksDir = path.join(root, "evals", "tasks");
const files = fs.existsSync(tasksDir) ? fs.readdirSync(tasksDir).filter((file) => file.endsWith(".md")) : [];

const section = (text, heading) => {
  const match = text.match(new RegExp(`^## ${heading}\\s*\\n([\\s\\S]*?)(?=\\n## |$)`, "m"));
  return match ? match[1].trim() : "";
};

const problems = [];
const tasks = [];
for (const file of files) {
  const full = path.join(tasksDir, file);
  const text = fs.readFileSync(full, "utf8");
  const meta = frontmatter(full) ?? {};
  const name = file.replace(/\.md$/, "");
  const prompt = section(text, "Prompt");
  const criteria = section(text, "Pass criteria");
  const [type, asset] = String(meta.asset ?? "").split("/");
  const singular = type === "skills" ? "skill" : type === "agents" ? "agent" : null;

  if (!meta.asset) problems.push(`evals/tasks/${file}: frontmatter needs "asset: skills/<name>" or "agents/<name>"`);
  else if (!singular) problems.push(`evals/tasks/${file}: unknown asset type "${type}"`);
  else if (!exists(singular, asset)) problems.push(`evals/tasks/${file}: unknown ${singular} "${asset}"`);
  if (!prompt) problems.push(`evals/tasks/${file}: missing "## Prompt" section`);
  if (!criteria) problems.push(`evals/tasks/${file}: missing "## Pass criteria" section`);

  tasks.push({ name, file: `evals/tasks/${file}`, asset: meta.asset, repeats: meta.repeats ?? "1", prompt, criteria });
}

if (command === "sheet" && wanted) {
  const task = tasks.find((entry) => entry.name === wanted);
  if (!task) {
    console.error(`error: no task "${wanted}"${tasks.length ? ` — available: ${tasks.map((entry) => entry.name).join(", ")}` : ""}`);
    process.exit(1);
  }
  const results = `evals/results/${task.name}-<date>.md`;
  console.log(`# ${task.name}\n`);
  console.log(`asset: ${task.asset}`);
  console.log(`runs: ${task.repeats}\n`);
  console.log(`1. Baseline — run the prompt without ${task.asset}.`);
  console.log(`2. With asset — run it again after loading ${task.asset} (for an agent, delegate to it).\n`);
  console.log(`Prompt:\n${task.prompt}\n`);
  console.log(`Pass criteria:\n${task.criteria}\n`);
  console.log(`Record both runs in ${results}: outcome per criterion, plus one line on`);
  console.log("what the asset changed. Two clean wins are enough to keep it; two losses");
  console.log("mean rewriting the description or removing the asset.");
  process.exit(0);
}

for (const problem of problems) console.error(`✗ ${problem}`);
if (tasks.length === 0) console.log("no eval tasks yet — add evals/tasks/<name>.md");

if (!check || problems.length === 0) {
  for (const task of tasks) {
    console.log(`${task.name.padEnd(28)} ${String(task.asset).padEnd(24)} runs ${task.repeats}`);
  }
  if (tasks.length) console.log("\nrun one: node scripts/evals.mjs sheet <task>");
}

if (problems.length) {
  console.error(`\n${problems.length} problem(s) in ${rel(tasksDir)}.`);
  process.exit(1);
}
