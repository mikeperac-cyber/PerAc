#!/usr/bin/env node
// What the catalogue costs in context, and which descriptions a harness cannot tell apart.
//
//   node scripts/budget.mjs
//   node scripts/budget.mjs --profile build
//   node scripts/budget.mjs --max 1500        # exit 1 above the budget
//   node scripts/budget.mjs --threshold 0.4   # report looser description overlaps
//   node scripts/budget.mjs --json
import { parseOrExit } from "./lib/cli.mjs";
import { ProfileError } from "./lib/profiles.mjs";
import { measure, forProfile, carried, total, byProfile, collisions } from "./lib/budget.mjs";

const SPEC = {
  name: "scripts/budget.mjs",
  summary: "Count the context the catalogued descriptions cost, per profile, and flag near-duplicates.",
  flags: ["json"],
  options: {
    profile: { label: "<name>" },
    max: { label: "<tokens>" },
    threshold: { label: "<0..1>", default: "0.5" },
  },
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const threshold = Number(args.options.threshold);
if (!(threshold > 0 && threshold <= 1)) {
  console.error(`error: --threshold "${args.options.threshold}" must be above 0 and at most 1`);
  process.exit(2);
}
const max = args.options.max === undefined ? null : Number(args.options.max);
if (max !== null && !(max > 0)) {
  console.error(`error: --max "${args.options.max}" is not a token count — try 1500`);
  process.exit(2);
}

let all;
let chosen;
try {
  all = measure();
  chosen = carried(forProfile(all, args.options.profile));
} catch (error) {
  if (!(error instanceof ProfileError)) throw error;
  console.error(`error: ${error.message}`);
  process.exit(1);
}

const spent = total(chosen);
const pairs = collisions(chosen, threshold);
const over = max !== null && spent > max;

if (args.flags.json) {
  console.log(
    JSON.stringify(
      {
        profile: args.options.profile ?? null,
        tokens: spent,
        max,
        over,
        assets: chosen.map(({ path, tokens, status }) => ({ path, tokens, status })),
        profiles: byProfile(all),
        collisions: pairs,
      },
      null,
      2,
    ),
  );
  process.exit(over ? 1 : 0);
}

console.log(`${chosen.length} asset(s)${args.options.profile ? ` in profile ${args.options.profile}` : ""} carry about ${spent} tokens of description\n`);
for (const asset of [...chosen].sort((a, b) => b.tokens - a.tokens)) {
  console.log(`  ${String(asset.tokens).padStart(4)}  ${asset.path}`);
}
if (!args.options.profile) {
  console.log("\nby profile:");
  for (const entry of byProfile(all)) console.log(`  ${String(entry.tokens).padStart(4)}  ${entry.profile} (${entry.assets} asset(s))`);
}
if (pairs.length) {
  console.log(`\n${pairs.length} pair(s) of descriptions overlap by ${threshold} or more:`);
  for (const pair of pairs) console.log(`  ${pair.similarity.toFixed(2)}  ${pair.a}  ~  ${pair.b}`);
} else {
  console.log(`\nno two descriptions overlap by ${threshold} or more`);
}
if (over) {
  console.error(`\nover budget: ${spent} tokens, limit ${max}`);
  process.exit(1);
}
