#!/usr/bin/env node
// Eval tasks describe one prompt, the asset under test, and the pass criteria. This
// script validates them, prints a run sheet, and can drive the two runs through a
// harness; grading what came back stays a human decision.
//
//   node scripts/evals.mjs                  # list tasks
//   node scripts/evals.mjs --check          # fail on a bad reference
//   node scripts/evals.mjs sheet <task>     # print how to run one by hand
//   node scripts/evals.mjs run <task> --prepare
//   node scripts/evals.mjs run <task> --model sonnet [--timeout 300] [--json]
import fs from "node:fs";
import path from "node:path";
import { root, rel, frontmatter } from "./lib/workspace.mjs";
import { exists } from "./lib/catalog.mjs";
import * as evidence from "./lib/evidence.mjs";
import { HARNESSES, argvFor, runDir, spawnHarness, withAssetPrompt, writeRun } from "./lib/evals-run.mjs";
import { parseOrExit } from "./lib/cli.mjs";

const SPEC = {
  name: "scripts/evals.mjs",
  summary: "List, validate and run eval tasks; grading stays with a human.",
  flags: ["check", "prepare", "json"],
  options: {
    model: { label: "<name>" },
    harness: { label: "<name>", default: "claude" },
    timeout: { label: "<seconds>", default: "300" },
  },
  names: ["command", "task"],
  max: 2,
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const [command, wanted] = args.positionals;
const check = args.flags.check;

const tasksDir = path.join(root, "evals", "tasks");
const files = fs.existsSync(tasksDir) ? fs.readdirSync(tasksDir).filter((file) => file.endsWith(".md")) : [];

// Line-based on purpose: a regex with `$` under /m stops at the first line end, which
// silently cut every prompt down to its opening sentence.
const section = (text, heading) => {
  const lines = text.split(/\r?\n/);
  const start = lines.findIndex((line) => line.trim() === `## ${heading}`);
  if (start === -1) return "";
  let end = start + 1;
  while (end < lines.length && !/^## /.test(lines[end])) end += 1;
  return lines.slice(start + 1, end).join("\n").trim();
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

const COMMANDS = ["run", "record", "sheet"];
if (command && !COMMANDS.includes(command)) {
  console.error(`error: unknown command "${command}" — expected ${COMMANDS.join(", ")}`);
  process.exit(2);
}

if (command === "run") {
  if (!wanted) {
    console.error(`error: name a task — available: ${tasks.map((entry) => entry.name).join(", ")}`);
    process.exit(1);
  }
  const task = tasks.find((entry) => entry.name === wanted);
  if (!task) {
    console.error(`error: no task "${wanted}"${tasks.length ? ` — available: ${tasks.map((entry) => entry.name).join(", ")}` : ""}`);
    process.exit(1);
  }
  if (!String(task.asset).startsWith("skills/")) {
    // Delegating to an agent is a different call, and a system prompt standing in for
    // a sub-agent would measure something the agent is never given.
    console.error(`error: ${task.asset} is an agent — running that eval means delegating; use "sheet ${task.name}"`);
    process.exit(2);
  }

  const harness = args.options.harness ?? "claude";
  const model = args.options.model ?? "";
  const timeout = Number(args.options.timeout);
  if (!Number.isFinite(timeout) || timeout <= 0) {
    console.error(`error: --timeout "${args.options.timeout}" must be a positive number of seconds`);
    process.exit(2);
  }
  if (!args.flags.prepare && !model) {
    console.error("error: --model <name> is required to run — the result has to record which model it judged");
    process.exit(2);
  }
  // Refuse before writing: a run directory for a harness that cannot run is only clutter.
  if (!args.flags.prepare && !HARNESSES.includes(harness)) {
    console.error(`error: ${harness} is not wired yet — run the prepared prompts by hand, or use ${HARNESSES.join(", ")}`);
    process.exit(2);
  }
  const skillText = fs.readFileSync(path.join(root, task.asset, "SKILL.md"), "utf8");
  const dir = runDir(task.name);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(
    path.join(dir, "plan.json"),
    `${JSON.stringify(
      {
        task: task.name,
        asset: task.asset,
        harness,
        model: model || "(not chosen yet)",
        withAsset: "the skill text is appended as a system prompt",
        prepared: new Date().toISOString(),
      },
      null,
      2,
    )}\n`,
  );
  fs.writeFileSync(path.join(dir, "baseline.prompt.txt"), `${task.prompt}\n`);
  fs.writeFileSync(path.join(dir, "with-asset.prompt.txt"), `${withAssetPrompt(task.prompt, task.asset, skillText)}\n`);

  if (args.flags.prepare) {
    console.log(`prepared ${rel(dir)}\n`);
    console.log("Both runs use the same prompt; the second one has the skill loaded. By hand:");
    console.log("  claude -p (Get-Content -Raw baseline.prompt.txt)");
    console.log("  claude -p (Get-Content -Raw with-asset.prompt.txt)");
    console.log("  # macOS/Linux: claude -p \"$(cat baseline.prompt.txt)\"");
    console.log(`\nthe runner passes the skill as a system prompt instead, then records both outputs under`);
    console.log(`${rel(dir)} — nothing is graded automatically: node scripts/evals.mjs run ${task.name} --model <name>`);
    process.exit(0);
  }

  const runs = [
    ["baseline", ""],
    ["with-asset", skillText],
  ];
  const summary = [];
  let failed = 0;
  for (const [name, systemPrompt] of runs) {
    const argv = argvFor(harness, { model, prompt: task.prompt, systemPrompt });
    const started = Date.now();
    const result = spawnHarness(harness, argv, {
      encoding: "utf8",
      timeout: timeout * 1000,
      maxBuffer: 64 * 1024 * 1024,
    });
    const ms = Date.now() - started;
    if (result.error) {
      console.error(`✗ ${name}: ${result.error.message}`);
      failed += 1;
      continue;
    }
    const exit = result.status ?? 1;
    const file = writeRun(dir, name, {
      task: task.name,
      harness,
      model,
      exit,
      ms,
      stdout: result.stdout ?? "",
      stderr: result.stderr ?? "",
    });
    if (exit !== 0) failed += 1;
    summary.push({ run: name, exit, ms, file: rel(file) });
    const progress = `${exit === 0 ? "✓" : "✗"} ${name}: exit ${exit}, ${(ms / 1000).toFixed(1)}s → ${rel(file)}`;
    if (args.flags.json) console.error(progress);
    else console.log(progress);
  }

  if (args.flags.json) {
    console.log(JSON.stringify({ task: task.name, dir: rel(dir), runs: summary }, null, 2));
    if (failed) {
      console.error(`\n${failed} run(s) did not finish — nothing to grade yet`);
      process.exit(1);
    }
    process.exit(0);
  }
  if (failed) {
    console.error(`\n${failed} run(s) did not finish — nothing to grade yet`);
    process.exit(1);
  }
  console.log(`\ngrade both runs against the criteria in ${rel(path.join(root, task.file))}, then:`);
  console.log(`  node scripts/evals.mjs record ${task.name}`);
  process.exit(0);
}
if (command === "record") {
  if (!wanted) {
    console.error(`error: name a task — available: ${tasks.map((entry) => entry.name).join(", ")}`);
    process.exit(1);
  }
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

if (command === "sheet") {
  if (!wanted) {
    console.error(`error: name a task — available: ${tasks.map((entry) => entry.name).join(", ")}`);
    process.exit(1);
  }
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
  if (tasks.length) console.log("\nrun one: node scripts/evals.mjs run <task> --model <name>  (or: sheet <task>)");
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
