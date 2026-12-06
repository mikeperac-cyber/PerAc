#!/usr/bin/env node
// Check that the harness really points at this repo: no dangling links, no foreign
// links, no copies that have silently drifted, MCP servers registered. Exit 1 on errors.
//
//   node scripts/doctor.mjs
//   node scripts/doctor.mjs --target codex
//   node scripts/doctor.mjs --dest .claude
//   node scripts/doctor.mjs --backups
//   node scripts/doctor.mjs --fix               # dry run: what it would repair
//   node scripts/doctor.mjs --fix --apply
import fs from "node:fs";
import path from "node:path";
import { root, readJson } from "./lib/workspace.mjs";
import { names } from "./lib/catalog.mjs";
import { linkState } from "./lib/link-state.mjs";
import { baseFor, resolveAsset, target, mcpConfig } from "./lib/harness-target.mjs";
import { linkOne } from "./lib/link-create.mjs";
import { execFileSync } from "node:child_process";
import * as catalogueIndex from "./lib/index.mjs";
import { parseOrExit } from "./lib/cli.mjs";

const SPEC = {
  name: "scripts/doctor.mjs",
  summary:
    "Verify the harness wiring: links into the repo, copies that drifted, entries the repo does not know, MCP registration, deprecated assets still linked.",
  flags: ["verbose", "backups", "fix", "apply"],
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

const errors = [];
const warnings = [];
const linked = [];
const missing = [];
const skipped = [];
// Repairs that are mechanical and reversible: an identical copy, or a link to nothing.
const repairs = [];

// Each pair is a harness destination and the repo asset it should point at.
const pairs = [];
for (const type of ["skill", "agent"]) {
  for (const name of names(type)) {
    const assetPath = type === "skill" ? `skills/${name}` : `agents/${name}.md`;
    // The Harnesses column decides; an asset for another harness is not missing here.
    if (!catalogueIndex.supports(targetName, assetPath)) {
      skipped.push(assetPath);
      continue;
    }
    pairs.push({
      label: assetPath,
      repo: path.join(root, assetPath),
      ...resolveAsset(targetName, type, name, args.options.dest),
    });
  }
}

for (const pair of pairs) {
  const state = linkState(pair.dest, pair.repo);
  const shown = path.relative(path.dirname(destDir), pair.dest).split(path.sep).join("/");

  switch (state.state) {
    case "linked":
      linked.push({ label: pair.label, target: state.target });
      // A deprecated asset still linked everywhere is the state deprecation should end.
      if (catalogueIndex.statusFor(pair.label) === "deprecated") {
        warnings.push(`${pair.label}: deprecated and still linked — unlink it, or drop the row's Status back to active`);
      }
      break;
    case "missing":
      missing.push(`${pair.label} -> ${shown}`);
      break;
    case "dangling":
      errors.push(`${pair.label}: dangling link -> ${state.target}`);
      repairs.push({ pair, action: "re-link", detail: `dangling link -> ${state.target}` });
      break;
    case "foreign":
      warnings.push(`${pair.label}: points outside the repo (${state.target})`);
      break;
    case "orphan":
      warnings.push(`${pair.label}: local copy with no counterpart in the repo`);
      break;
    case "copy":
      if (state.drifted) {
        errors.push(`${pair.label}: copy has drifted from the repo — merge it back, then re-link`);
      } else {
        warnings.push(`${pair.label}: copy (identical now, will drift) — node scripts/doctor.mjs --fix --apply`);
        repairs.push({ pair, action: "replace copy", detail: "identical copy, kept as a .bak-* file" });
      }
      break;
    default:
      warnings.push(`${pair.label}: unrecognised state ${state.state}`);
  }
}

/* -------------------------------------------------------------------- fix  */

// doctor could name these two states but only "fix it by hand". Both repairs are
// mechanical, and both keep what was there: an identical copy is renamed aside before
// the link is created, and a dangling link holds no content.
if (args.flags.fix) {
  if (repairs.length === 0) {
    console.log(`nothing to repair in ${destDir}`);
  } else if (!args.flags.apply) {
    console.log(`${repairs.length} repair(s) possible (dry run — add --apply):`);
    for (const item of repairs) console.log(`  ${item.action}: ${item.pair.label} — ${item.detail}`);
  } else {
    const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
    for (const item of repairs) {
      const { pair } = item;
      if (item.action === "replace copy") {
        const backup = `${pair.dest}.bak-${stamp}`;
        fs.renameSync(pair.dest, backup);
        console.log(`✓ ${pair.label}: copy kept as ${path.basename(backup)}`);
      } else {
        try {
          fs.unlinkSync(pair.dest);
        } catch {
          fs.rmdirSync(pair.dest);
        }
      }
      const done = linkOne({ src: pair.repo, dest: pair.dest, dir: pair.dir });
      console.log(`✓ ${pair.label}: ${done}`);
    }
    // The findings above are now stale: drop what was just repaired.
    const fixed = repairs.map((item) => item.pair.label);
    for (const list of [errors, warnings]) {
      for (let i = list.length - 1; i >= 0; i -= 1) {
        if (fixed.some((label) => list[i].startsWith(label))) list.splice(i, 1);
      }
    }
    for (const item of repairs) linked.push({ label: item.pair.label, target: path.relative(root, item.pair.repo) });
  }
}

/* -------------------------------------------------------------------- mcp  */

// MCP servers are registered in the harness config, not linked into a folder, so they
// were the one asset type doctor never looked at.
for (const name of names("mcp")) {
  const assetPath = `mcp/${name}`;
  if (!catalogueIndex.supports(targetName, assetPath)) continue;
  const entry = path.join(root, assetPath, "dist", "index.js");
  if (!fs.existsSync(entry)) {
    warnings.push(`${assetPath}: not built — cd ${assetPath} && bun install && bun run build`);
    continue;
  }

  let configFile;
  try {
    configFile = mcpConfig(targetName, args.options.dest);
  } catch (error) {
    warnings.push(`${assetPath}: ${error.message}`);
    break;
  }
  const config = readJson(configFile, null);
  if (config === null) {
    missing.push(`${assetPath} -> ${configFile} does not exist`);
    continue;
  }
  const registered = config.mcpServers?.[name];
  if (!registered) {
    warnings.push(`${assetPath}: not registered in ${configFile} — node scripts/mcp-test.mjs --register --apply`);
    continue;
  }
  const commandArgs = Array.isArray(registered.args) ? registered.args : [];
  if (!commandArgs.some((arg) => typeof arg === "string" && arg.startsWith(root + path.sep))) {
    warnings.push(`${assetPath}: registered entry does not point into this repo`);
    continue;
  }
  linked.push({ label: assetPath, target: configFile });
}

/* -------------------------------------------------------------------- hook */

// The repo ships a pre-commit hook, and nothing enables it: core.hooksPath is per clone,
// so a fresh machine commits unchecked while the README promises otherwise. Say so here
// rather than leaving the fix to whoever reads hooks/pre-commit.
if (fs.existsSync(path.join(root, "hooks", "pre-commit"))) {
  let hooksPath = "";
  try {
    hooksPath = execFileSync("git", ["config", "--get", "core.hooksPath"], { cwd: root, encoding: "utf8" }).trim();
  } catch {
    hooksPath = "";
  }
  if (hooksPath !== "hooks") {
    warnings.push(`pre-commit hook not enabled (core.hooksPath is ${hooksPath || "unset"}) — node bin/perac init`);
  }
}

/* ----------------------------------------------------------------- foreign */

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

if (skipped.length) {
  console.log(`\nnot for ${targetName} (${skipped.length}, per INDEX.md): ${skipped.join(", ")}`);
}

if (errors.length) {
  console.error(`\n${errors.length} error(s), ${warnings.length} warning(s), ${linked.length} healthy link(s).`);
  process.exit(1);
}
console.log(`\n${linked.length} healthy link(s), ${warnings.length} warning(s).`);
