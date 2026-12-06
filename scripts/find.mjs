#!/usr/bin/env node
// Search the catalogue the way the librarian skill does, but as data.
//
//   node scripts/find.mjs "release notes for a hotfix"
//   node scripts/find.mjs review --limit 3 --json
import { assets } from "./lib/catalog.mjs";
import * as catalogueIndex from "./lib/index.mjs";
import { parseOrExit } from "./lib/cli.mjs";
import { rank } from "./lib/search.mjs";

const SPEC = {
  name: "scripts/find.mjs",
  summary: "Rank the catalogued assets against a free-text query.",
  flags: ["json", "all"],
  options: { limit: { label: "<count>", default: "5" } },
  names: ["query"],
  min: 1,
  variadic: true,
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const limit = Number(args.options.limit);
if (!Number.isInteger(limit) || limit < 1) {
  console.error(`error: --limit "${args.options.limit}" must be a whole number of at least 1`);
  process.exit(2);
}
const query = args.positionals.join(" ");

// Templates and retired assets are not something to reach for; --all shows them anyway.
const pool = assets().map((asset) => ({ ...asset, status: catalogueIndex.statusFor(asset.path) ?? "active" }));
const rows = args.flags.all ? pool : pool.filter((asset) => asset.status !== "deprecated");
const hits = rank(query, rows, { limit }).map(({ type, name, path, description, status, score }) => ({
  type,
  name,
  path,
  description,
  status,
  score: Number(score.toFixed(2)),
}));

if (args.flags.json) {
  console.log(JSON.stringify({ query, hits }, null, 2));
  process.exit(0);
}
if (hits.length === 0) {
  console.log(`nothing in the catalogue matches "${query}" — a gap, if the task recurs: node scripts/suggest.mjs`);
  process.exit(0);
}
for (const hit of hits) {
  console.log(`${hit.score.toFixed(2)}  ${hit.path}  [${hit.status}]`);
  console.log(`      ${hit.description}`);
}
