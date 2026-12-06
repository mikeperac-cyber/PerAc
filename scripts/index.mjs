#!/usr/bin/env node
// INDEX.md as something the scripts maintain: --check lists rows that disagree with the
// asset, --fix rewrites them. Status and Harnesses stay human decisions, and a row whose
// asset is gone is reported, never deleted.
//
//   node scripts/index.mjs            # dry run: what --fix would change
//   node scripts/index.mjs --check    # the same, exit 1 when anything differs
//   node scripts/index.mjs --fix
//   node scripts/index.mjs --file INDEX.md --check   # a copy, for tests
import fs from "node:fs";
import path from "node:path";
import { names, pathOf, describe } from "./lib/catalog.mjs";
import * as catalogueIndex from "./lib/index.mjs";
import { parseOrExit } from "./lib/cli.mjs";

const SPEC = {
  name: "scripts/index.mjs",
  summary: "Check or rewrite the INDEX.md rows so they match the assets: description from frontmatter, missing rows appended.",
  flags: ["check", "fix"],
  options: { file: { label: "<path>", default: catalogueIndex.INDEX_FILE } },
};

const args = parseOrExit(process.argv.slice(2), SPEC);
if (args.flags.check && args.flags.fix) {
  console.error("error: --check and --fix are different verbs — choose one");
  process.exit(2);
}

const file = args.options.file;
if (!fs.existsSync(file)) {
  console.error(`error: ${file} does not exist`);
  process.exit(1);
}

const text = fs.readFileSync(file, "utf8");
const current = catalogueIndex.rows(file);
const byPath = new Map(current.map((row) => [row.path, row]));

// One expected row per asset: everything but the description and the path is the human's
// call, so an existing row keeps its Harnesses and Status cells verbatim.
const expected = [];
const stale = [];
for (const type of ["skill", "agent", "mcp", "plugin"]) {
  for (const name of names(type)) {
    const assetPath = pathOf(type, name);
    const existing = byPath.get(assetPath);
    expected.push({
      type,
      name,
      path: assetPath,
      description: describe(type, name) || "TODO: one sentence on what this is and when to use it.",
      harnesses: existing?.harnesses ?? "claude",
      status: existing?.status ?? "active",
    });
  }
}

const normal = (value) => String(value ?? "").replace(/\s+/g, " ").trim();
const changes = [];
for (const row of expected) {
  const existing = byPath.get(row.path);
  if (!existing) changes.push({ path: row.path, what: "missing row" });
  else if (normal(existing.description) !== normal(row.description)) {
    changes.push({ path: row.path, what: "description" });
  }
}
// `names()` skips the `_template` assets, and profiles are not catalogued by this
// command at all: those rows are not ours to judge, let alone delete.
const managed = (assetPath) => /^(skills|agents|mcp|plugins)\/[^_]/.test(assetPath);
const known = new Set(expected.map((row) => row.path));
for (const row of current) if (managed(row.path) && !known.has(row.path)) stale.push(row.path);

// Padding is cosmetic but it is still drift: `--fix` re-lays the table, so `--check`
// has to be able to say the file is not in that state yet.
const layout = catalogueIndex.render(text, current) !== text;

const label = path.basename(file);

if (changes.length === 0 && stale.length === 0 && !layout) {
  console.log(`${label} matches ${expected.length} catalogued asset(s) in ${current.length} row(s)`);
  process.exit(0);
}

if (changes.length) {
  console.log(args.flags.fix ? `rewriting ${changes.length} row(s):` : `${changes.length} row(s) differ (dry run — add --fix):`);
  for (const change of changes) console.log(`  ${change.what === "missing row" ? "+" : "~"} ${change.path}: ${change.what}`);
}
if (layout) {
  console.log(args.flags.fix ? `  ~ ${label}: column padding re-laid` : `  ~ ${label}: column padding (dry run — add --fix)`);
}
if (stale.length) {
  console.warn(`! ${stale.length} row(s) have no asset: ${stale.join(", ")} — delete them by hand if the asset is gone`);
}

if (args.flags.fix) {
  // Existing rows keep their place, including the ones this command does not manage;
  // only the missing assets are appended.
  const ordered = current.map((row) => expected.find((entry) => entry.path === row.path) ?? row);
  for (const row of expected) if (!byPath.has(row.path)) ordered.push(row);
  fs.writeFileSync(file, catalogueIndex.render(text, ordered));
  console.log(`\n${label} rewritten — ${ordered.length} row(s)`);
  process.exit(0);
}

if (args.flags.check) process.exit(1);
