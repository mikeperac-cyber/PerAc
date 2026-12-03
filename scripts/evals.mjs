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
import * as evidence from "./lib/evidence.mjs";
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

if (command === "record" && wanted) {
  const task = tasks.find((entry) => entry.name === wanted);
  if (!task) {
    console.error(`error: no task "${wanted}"${tasks.length ? ` — available: ${tasks.map((entry) => entry.name).join(", ")}` : ""}`);
    process.exit(1);
  }
  const file = evidence.resultFile(task.name);
  if (fs.existsSync(file)) {
    console.error(`error: ${rel(file)} already exists — edit that file rather than recording twice`);
    process.exit(1);
  }
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(
    file,
    [
      "---",
      `task: ${task.name}`,
      `asset: ${task.asset}`,
      `recorded: ${new Date().toISOString().slice(0, 10)}`,
      // A win against another model or another harness proves nothing about this one.
      "model: <the model you ran>",
      "harness: <claude|codex>",
      "---",
      "",
      `# ${task.name}`,
      "",
      `## Baseline — ${task.asset} not loaded`,
      "- <criterion>: pass/fail — <one line of what happened>",
      "",
      `## With asset — ${task.asset} loaded`,
      "- <criterion>: pass/fail — <one line of what changed>",
      "",
      "## Verdict",
      "",
      "- <keep / narrow the description / remove>",
      "",
    ].join("\n"),
  );
  console.log(`recorded ${rel(file)}\n`);
  console.log("fill in both runs, then: node scripts/check.mjs");
  process.exit(0);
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
  console.log("what the asset changed. Keep model: and harness: identical in both runs —");
  console.log("a win against another model or harness is not evidence for this one.");
  console.log("Two clean wins are enough to keep it; two losses");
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
  const recorded = evidence.results();
  const pending = evidence.tasksWithoutResults();
  console.log(
    `\n${recorded.length} recorded result(s) in evals/results/${pending.length ? `, ${pending.length} task(s) still unrecorded` : ""}`,
  );
  if (tasks.length && pending.length) console.log("record one: node scripts/evals.mjs record <task>");
}

if (problems.length) {
  console.error(`\n${problems.length} problem(s) in ${rel(tasksDir)}.`);
  process.exit(1);
}
