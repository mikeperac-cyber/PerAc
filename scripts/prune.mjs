#!/usr/bin/env node
// One keep / narrow / deprecate scorecard per asset, joined from use, evals and profiles.
//
//   node scripts/prune.mjs                  # dry run
//   node scripts/prune.mjs --stale 90d      # a use older than this no longer counts
//   node scripts/prune.mjs --apply          # write the deprecate and promote verdicts to INDEX.md
//   node scripts/prune.mjs --json
import { scan, sources } from "./lib/usage.mjs";
import * as catalogueIndex from "./lib/index.mjs";
import { parseOrExit } from "./lib/cli.mjs";
import { parseDuration } from "./lib/text.mjs";
import { scorecard, ACTIONS } from "./lib/prune.mjs";

const SPEC = {
  name: "scripts/prune.mjs",
  summary: "Score each skill and agent keep / narrow / deprecate from recorded use, evals and profiles.",
  flags: ["apply", "json"],
  options: {
    stale: { label: "<n[d|w|m|y]>", default: "0" },
    source: { label: "<claude|codex|all>", default: "all" },
  },
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const staleDays = parseDuration(args.options.stale);
if (staleDays === null) {
  console.error(`error: --stale "${args.options.stale}" is not a duration — try 90, 30d, 12w, 6m or 1y`);
  process.exit(2);
}
const source = args.options.source;
if (source !== "all" && !sources.includes(source)) {
  console.error(`error: unknown source "${source}" — expected ${sources.join(", ")} or all`);
  process.exit(1);
}

const scanned = scan({ source });
if (scanned.files === 0) {
  console.error("error: no transcripts found — without them every asset would look unused, so nothing is scored");
  process.exit(1);
}
const cards = scorecard(scanned.rows, { staleDays });
const date = (time) => (time ? new Date(time).toISOString().slice(0, 10) : "—");

const actionable = cards.filter((card) => ACTIONS[card.verdict]);
const applied = [];
if (args.flags.apply) {
  for (const card of actionable) {
    if (catalogueIndex.setStatus(card.path, ACTIONS[card.verdict])) applied.push({ path: card.path, status: ACTIONS[card.verdict] });
  }
}

if (args.flags.json) {
  console.log(JSON.stringify({ scannedFiles: scanned.files, staleDays, cards, applied }, null, 2));
  process.exit(0);
}

console.log(`scored ${cards.length} asset(s) from ${scanned.files} transcript(s)${staleDays ? `, using the last ${staleDays} day(s)` : ""}\n`);
for (const card of cards) {
  console.log(`  ${card.verdict.padEnd(9)} ${card.path.padEnd(30)} ${String(card.hits).padStart(4)} hit(s)  last ${date(card.last)}`);
  console.log(`            ${card.reason}`);
}
if (args.flags.apply) {
  console.log(applied.length ? `\nINDEX.md: ${applied.map((entry) => `${entry.path} → ${entry.status}`).join(", ")}` : "\nnothing to write");
} else if (actionable.length) {
  console.log(`\n${actionable.length} verdict(s) --apply would write to INDEX.md (a status change, reversible).`);
}
console.log(
  "\nuse is read from tool calls the harness recorded; Codex records none for skills, so an asset used only\n" +
    "there scores as unused. Treat deprecate as a question to answer, not an order.",
);
