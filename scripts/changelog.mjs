#!/usr/bin/env node
// What changed in a skill or agent, straight from git history.
//
//   node scripts/changelog.mjs                     # every asset, latest few commits each
//   node scripts/changelog.mjs code-review simplify
//   node scripts/changelog.mjs --since v0.3        # only assets changed after that ref
//   node scripts/changelog.mjs --limit 20 --json
import { parseOrExit } from "./lib/cli.mjs";
import { commits, refExists, resolveAsset, allAssets } from "./lib/changelog.mjs";

const SPEC = {
  name: "scripts/changelog.mjs",
  summary: "List the commits that changed each skill or agent, newest first.",
  flags: ["json"],
  options: {
    since: { label: "<ref>" },
    limit: { label: "<count>", default: "5" },
  },
  names: ["asset"],
  variadic: true,
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const limit = Number(args.options.limit);
if (!Number.isInteger(limit) || limit < 1) {
  console.error(`error: --limit "${args.options.limit}" must be a whole number of at least 1`);
  process.exit(2);
}
const since = args.options.since ?? null;
if (since && !refExists(since)) {
  console.error(`error: --since "${since}" is not a commit, tag or branch in this repository`);
  process.exit(1);
}

const wanted = args.positionals.length ? args.positionals : null;
const targets = [];
for (const input of wanted ?? allAssets()) {
  const resolved = resolveAsset(input);
  if (!resolved) {
    console.error(`error: no skill or agent "${input}"`);
    process.exit(1);
  }
  targets.push(resolved);
}

let report;
try {
  report = targets.map((assetPath) => ({ asset: assetPath, commits: commits(assetPath, { since, limit }) }));
} catch (error) {
  console.error(`error: ${error.message}`);
  process.exit(1);
}
// Asking for the whole workspace since a ref means "what moved", so quiet assets drop out.
const shown = since && !wanted ? report.filter((entry) => entry.commits.length) : report;

if (args.flags.json) {
  console.log(JSON.stringify({ since, limit, assets: shown }, null, 2));
  process.exit(0);
}
if (shown.length === 0) {
  console.log(`nothing changed since ${since}`);
  process.exit(0);
}
for (const entry of shown) {
  console.log(`${entry.asset} (${entry.commits.length}${entry.commits.length === limit ? "+" : ""})`);
  if (entry.commits.length === 0) console.log("  no commits yet — it is not committed");
  for (const commit of entry.commits) console.log(`  ${commit.hash} ${commit.date} ${commit.subject}`);
}
