#!/usr/bin/env node
// Check that the harness really points at this repo: no dangling links, no foreign
// links, no copies that have silently drifted. Exit 1 on errors.
//
//   node scripts/doctor.mjs
//   node scripts/doctor.mjs --target codex
//   node scripts/doctor.mjs --dest .claude
//   node scripts/doctor.mjs --backups
import fs from "node:fs";
import path from "node:path";
import { root } from "./lib/workspace.mjs";
import { names } from "./lib/catalog.mjs";
import { linkState } from "./lib/link-state.mjs";
import { baseFor, resolveAsset, target } from "./lib/harness-target.mjs";
import { parseOrExit } from "./lib/cli.mjs";

const SPEC = {
  name: "scripts/doctor.mjs",
  summary: "Verify the harness wiring: links into the repo, copies that drifted, entries the repo does not know.",
  flags: ["verbose", "backups"],
  options: {
    target: { label: "<claude|codex>", default: "claude" },
    dest: { label: "<path>" },
  },
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const targetName = args.options.target;

let destDir;
try {
  target(targetName);
  destDir = baseFor(targetName, args.options.dest);
} catch (error) {
  console.error(`error: ${error.message}`);
  process.exit(1);
}

const errors = [];
const warnings = [];
/* ---------------------------------------------------------------- backups */

// link.mjs --import and harness.mjs both leave timestamped backups behind; nothing
// pruned or listed them, so the only record of an old settings file was a name you had
// to guess. --backups is the audit: what was replaced, and when.
function reportBackups() {
  const found = [];
  const stamp = (file) => {
    // link.mjs writes a .bak-<ISO> suffix and .perac-backup a bare ISO dir name;
    // both are dated, so look for the timestamp anywhere rather than after .bak-.
    const dated = file.match(/(\d{4}-\d{2}-\d{2}T[\d-]+)/);
    if (dated) return dated[1].replace(/T/, " ");

    // A suffix no current script writes (an older .bak-doctor): show it literally.
    // "unknown date" did not say which backup it was, or that it had no date at all.
    const mark = file.indexOf(".bak-");
    if (mark !== -1) return `suffix "${file.slice(mark + ".bak-".length)}"`;
    return "no timestamp";
  };

  if (fs.existsSync(destDir)) {
    for (const entry of fs.readdirSync(destDir, { withFileTypes: true })) {
      if (entry.isFile() && entry.name.includes(".bak-")) {
        found.push({ label: path.join(destDir, entry.name), when: stamp(entry.name) });
      }
    }
  }

  const importDir = path.join(destDir, ".perac-backup");
  if (fs.existsSync(importDir)) {
    for (const entry of fs.readdirSync(importDir, { withFileTypes: true })) {
      const full = path.join(importDir, entry.name);
      const count = entry.isDirectory() ? fs.readdirSync(full).length : 0;
      found.push({ label: full, when: stamp(entry.name), count });
    }
  }

  found.sort((a, b) => a.when.localeCompare(b.when));
  if (found.length === 0) {
    console.log(`no backups in ${destDir}`);
    return;
  }
  console.log(`${found.length} backup(s) in ${destDir}, oldest first:\n`);
  for (const item of found) {
    const detail = item.count === undefined ? "" : ` (${item.count} asset(s))`;
    // A dated stamp is 19 characters; pad so the file names line up with the suffixes.
    console.log(`  ${item.when.padEnd(20)}  ${path.basename(item.label)}${detail}`);
  }
  console.log(`\nnothing here is needed once the wiring is healthy — delete a ${path.basename(destDir)}/.bak-* file, or the whole .perac-backup folder, by hand.`);
}

if (args.flags.backups) {
  reportBackups();
  process.exit(0);
}

const linked = [];
const missing = [];

// Each pair is a harness destination and the repo asset it should point at.
const pairs = [
  ...names("skill").map((name) => ({
    label: `skills/${name}`,
    repo: path.join(root, "skills", name),
    ...resolveAsset(targetName, "skill", name, args.options.dest),
  })),
  ...names("agent").map((name) => ({
    label: `agents/${name}.md`,
    repo: path.join(root, "agents", `${name}.md`),
    ...resolveAsset(targetName, "agent", name, args.options.dest),
  })),
];

for (const pair of pairs) {
  const state = linkState(pair.dest, pair.repo);
  const shown = path.relative(path.dirname(destDir), pair.dest).split(path.sep).join("/");

  switch (state.state) {
    case "linked":
      linked.push({ label: pair.label, target: state.target });
      break;
    case "missing":
      missing.push(`${pair.label} -> ${shown}`);
      break;
    case "dangling":
      errors.push(`${pair.label}: dangling link -> ${state.target}`);
      break;
    case "foreign":
      warnings.push(`${pair.label}: points outside the repo (${state.target})`);
      break;
    case "orphan":
      warnings.push(`${pair.label}: local copy with no counterpart in the repo`);
      break;
    case "copy":
      if (state.drifted) errors.push(`${pair.label}: copy has drifted from the repo — merge it back, then re-link`);
      else warnings.push(`${pair.label}: copy (identical now, will drift) — re-run: node scripts/link.mjs --apply --force`);
      break;
    default:
      warnings.push(`${pair.label}: unrecognised state ${state.state}`);
  }
}

// Entries in the harness that the repo does not know about.
const foreign = [];
const known = new Set(pairs.map((pair) => path.basename(pair.dest)));
for (const [sub, label] of [
  ["skills", "skills"],
  ["agents", "agents"],
]) {
  const dir = path.join(destDir, sub);
  if (!fs.existsSync(dir)) continue;
  for (const entry of fs.readdirSync(dir)) {
    if (entry.startsWith(".") || entry === "README.md") continue;
    if (!known.has(entry)) foreign.push(`${label}/${entry}`);
  }
}

// Link, import or ignore them — but do not print hundreds of lines by default.
if (foreign.length) {
  warnings.push(`${foreign.length} entr${foreign.length === 1 ? "y" : "ies"} in ${destDir} not in the repo (not linked, not a problem)`);
  if (args.flags.verbose) {
    for (const entry of foreign) console.warn(`!  ${entry}`);
  } else {
    for (const entry of foreign.slice(0, 5)) console.warn(`!  ${entry}`);
    if (foreign.length > 5) console.warn(`!  … and ${foreign.length - 5} more (--verbose to list, --import to adopt)`);
  }
}

for (const warning of warnings) console.warn(`! ${warning}`);
for (const error of errors) console.error(`✗ ${error}`);
for (const item of linked) console.log(`✓ ${item.label} -> ${item.target}`);

if (!fs.existsSync(destDir)) {
  console.warn(`! ${destDir} does not exist yet — nothing has been linked into this harness`);
}

// Always name the gap: on a fresh harness nothing is linked, so gating this on
// linked.length made the one useful line disappear exactly when it was needed.
if (missing.length) {
  console.log(`\nnot linked (${missing.length}):`);
  for (const item of missing) console.log(`  - ${item}`);
}

if (errors.length) {
  console.error(`\n${errors.length} error(s), ${warnings.length} warning(s), ${linked.length} healthy link(s).`);
  process.exit(1);
}
console.log(`\n${linked.length} healthy link(s), ${warnings.length} warning(s).`);
