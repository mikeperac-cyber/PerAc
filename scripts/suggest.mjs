#!/usr/bin/env node
// Candidate skills from what you actually ask for: recurring prompts no asset covers.
//
//   node scripts/suggest.mjs
//   node scripts/suggest.mjs --min 5 --top 15
//   node scripts/suggest.mjs --all      # include the groups an asset already covers
//   node scripts/suggest.mjs --json
import { assets } from "./lib/catalog.mjs";
import * as catalogueIndex from "./lib/index.mjs";
import { parseOrExit } from "./lib/cli.mjs";
import { collect, cluster, annotate } from "./lib/suggest.mjs";

const SPEC = {
  name: "scripts/suggest.mjs",
  summary: "Group the prompts typed in your Claude transcripts and list the recurring ones no asset covers.",
  flags: ["all", "json"],
  options: {
    min: { label: "<count>", default: "5" },
    top: { label: "<count>", default: "20" },
  },
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const min = Number(args.options.min);
const top = Number(args.options.top);
for (const [name, value] of [["min", min], ["top", top]]) {
  if (!Number.isInteger(value) || value < 1) {
    console.error(`error: --${name} "${args.options[name]}" must be a whole number of at least 1`);
    process.exit(2);
  }
}

const { files, prompts } = collect({ source: "claude" });
if (files === 0) {
  if (args.flags.json) {
    console.log(JSON.stringify({ files: 0, prompts: 0, min, groups: [] }, null, 2));
  } else {
    console.log("no Claude transcripts found — nothing to mine");
  }
  process.exit(0);
}

const rows = assets().filter(
  (asset) => (asset.type === "skill" || asset.type === "agent") && catalogueIndex.statusFor(asset.path) !== "deprecated",
);
const groups = annotate(cluster(prompts, { minCount: min }), rows);
const gaps = groups.filter((group) => !group.coveredBy);
const shown = (args.flags.all ? groups : gaps).slice(0, top);

if (args.flags.json) {
  console.log(JSON.stringify({ files, prompts: prompts.length, min, groups: shown }, null, 2));
  process.exit(0);
}

console.log(`read ${prompts.length} typed prompt(s) from ${files} Claude transcript(s)`);
console.log(`${groups.length} recurring group(s) (${min}+ prompts each); ${gaps.length} no asset covers\n`);
if (shown.length === 0) {
  console.log("nothing recurring is uncovered at this threshold — try --min 3");
} else {
  for (const group of shown) {
    const note = group.coveredBy ? `covered by ${group.coveredBy}` : group.closest ? `nearest ${group.closest}` : "no near asset";
    console.log(`  ${String(group.count).padStart(4)}×  ${group.key.padEnd(24)} ${note}`);
    console.log(`         e.g. ${group.example}`);
  }
}
console.log(
  "\ngroups are the first two content words of a prompt: a hint at what to build, not a measurement.\n" +
    "Codex transcripts are not read (its prompts are not recorded in a form this can select reliably).",
);
