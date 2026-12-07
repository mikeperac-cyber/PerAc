#!/usr/bin/env node
// Routing evals: does a prompt reach the asset meant for it, judged from descriptions alone?
//
//   node scripts/route.mjs                       # offline: the lexical router, no model
//   node scripts/route.mjs --check               # validate the cases, run nothing
//   node scripts/route.mjs --model sonnet        # one call: a model routes every case
//   node scripts/route.mjs --min 0.8             # exit 1 below that accuracy
//   node scripts/route.mjs --json
import { assets } from "./lib/catalog.mjs";
import * as catalogueIndex from "./lib/index.mjs";
import { parseOrExit } from "./lib/cli.mjs";
import { argvFor, spawnHarness } from "./lib/evals-run.mjs";
import { load, lexicalRoute, buildPrompt, parseAnswers, score, confusions } from "./lib/route.mjs";

const SPEC = {
  name: "scripts/route.mjs",
  summary: "Test whether the catalogue descriptions route each prompt to the intended asset.",
  flags: ["check", "json"],
  options: {
    model: { label: "<name>" },
    min: { label: "<0..1>" },
    timeout: { label: "<seconds>", default: "300" },
  },
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const min = args.options.min === undefined ? null : Number(args.options.min);
if (min !== null && !(min >= 0 && min <= 1)) {
  console.error(`error: --min "${args.options.min}" must be between 0 and 1`);
  process.exit(2);
}
const timeout = Number(args.options.timeout);
if (!Number.isFinite(timeout) || timeout <= 0) {
  console.error(`error: --timeout "${args.options.timeout}" must be a positive number of seconds`);
  process.exit(2);
}

const { cases, problems } = load();
for (const problem of problems) console.error(`✗ ${problem}`);
if (problems.length) process.exit(1);
if (cases.length === 0) {
  console.log("no routing cases yet — add evals/routes/<name>.md with lines like: - <prompt> -> skills/<name>");
  process.exit(0);
}
if (args.flags.check) {
  console.log(`✓ ${cases.length} routing case(s) valid`);
  process.exit(0);
}

// A deprecated asset is not linked, so a harness cannot route to it.
// Cases name an agent as `agents/<name>`, so the catalogue the router sees drops the `.md`
// INDEX.md adds (the status is read first, while the path still matches the row).
const rows = assets()
  .filter((asset) => (asset.type === "skill" || asset.type === "agent") && catalogueIndex.statusFor(asset.path) !== "deprecated")
  .map((asset) => ({ ...asset, path: asset.path.replace(/\.md$/, "") }));

let chosen;
let router = "lexical (offline)";
if (args.options.model) {
  router = `model ${args.options.model}`;
  const prompt = buildPrompt(rows, cases);
  const argv = argvFor("claude", { model: args.options.model, prompt });
  const started = Date.now();
  const result = spawnHarness("claude", argv, {
    encoding: "utf8",
    timeout: timeout * 1000,
    maxBuffer: 16 * 1024 * 1024,
  });
  if (result.error || result.status !== 0) {
    console.error(`error: the model call failed — ${result.error?.message ?? (result.stderr || `exit ${result.status}`).trim()}`);
    process.exit(1);
  }
  chosen = parseAnswers(result.stdout, cases.length, rows.map((row) => row.path));
  const unanswered = chosen.filter((answer) => answer === null).length;
  if (unanswered) console.error(`! ${unanswered} case(s) got no usable answer and count as wrong (${((Date.now() - started) / 1000).toFixed(1)}s)`);
} else {
  chosen = cases.map((entry) => lexicalRoute(entry.prompt, rows));
}

const scored = score(cases, chosen);
const wrong = scored.results.filter((entry) => !entry.ok);
const split = confusions(scored.results);

if (args.flags.json) {
  console.log(JSON.stringify({ router, ...scored, confusions: split }, null, 2));
} else {
  console.log(`router: ${router}`);
  console.log(`${scored.right} of ${scored.total} routed to the intended asset (${(scored.accuracy * 100).toFixed(0)}%)\n`);
  for (const entry of wrong) {
    console.log(`  ✗ ${entry.prompt}`);
    console.log(`      expected ${entry.expected}, got ${entry.chosen ?? "nothing"}`);
  }
  if (split.length) {
    console.log("\nwhere descriptions pull the wrong way:");
    for (const entry of split) console.log(`  ${entry.count}×  ${entry.pair}`);
  }
  if (wrong.length === 0) console.log("every case routes to its asset");
  if (!args.options.model) {
    console.log("\nthe offline router counts shared words; a miss here is a hint, a model run is the evidence.");
  }
}
if (min !== null && scored.accuracy < min) {
  console.error(`\nbelow --min: ${(scored.accuracy * 100).toFixed(0)}% < ${(min * 100).toFixed(0)}%`);
  process.exit(1);
}
