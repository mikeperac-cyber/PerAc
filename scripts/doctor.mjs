#!/usr/bin/env node
// Check that the harness really points at this repo: no dangling links, no foreign
// links, no copies that have silently drifted. Exit 1 on errors.
//
//   node scripts/doctor.mjs
//   node scripts/doctor.mjs --dest .claude
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { root, rel, inside, skills, agents } from "./lib/workspace.mjs";

const args = process.argv.slice(2);
const value = (flag, fallback) => {
  const i = args.indexOf(flag);
  return i === -1 ? fallback : args[i + 1];
};
const destDir = path.resolve(value("--dest", path.join(os.homedir(), ".claude")));

const errors = [];
const warnings = [];
const linked = [];

function hash(target) {
  const digest = crypto.createHash("sha256");
  const walk = (current) => {
    const stat = fs.statSync(current);
    if (stat.isDirectory()) {
      for (const name of fs.readdirSync(current).sort()) walk(path.join(current, name));
    } else {
      digest.update(path.relative(target, current));
      digest.update(fs.readFileSync(current));
    }
  };
  walk(target);
  return digest.digest("hex");
}

function inspect(label, linkPath, repoPath) {
  let stat;
  try {
    stat = fs.lstatSync(linkPath);
  } catch {
    return { linked: false };
  }

  if (stat.isSymbolicLink()) {
    let real;
    try {
      real = fs.realpathSync(linkPath);
    } catch {
      errors.push(`${label}: dangling link -> ${fs.readlinkSync(linkPath)}`);
      return { linked: false };
    }
    if (!inside(real)) {
      warnings.push(`${label}: points outside the repo (${real})`);
      return { linked: false };
    }
    if (!fs.existsSync(real)) {
      errors.push(`${label}: link target no longer exists (${rel(real)})`);
      return { linked: false };
    }
    linked.push({ label, target: rel(real) });
    return { linked: true };
  }

  if (!fs.existsSync(repoPath)) {
    warnings.push(`${label}: local copy with no counterpart in the repo`);
    return { linked: false };
  }
  if (hash(linkPath) === hash(repoPath)) {
    warnings.push(`${label}: copy (identical now, will drift) — re-run: node scripts/link.mjs --apply --force`);
  } else {
    errors.push(`${label}: copy has drifted from the repo — merge it back, then re-link`);
  }
  return { linked: false };
}

const pairs = [
  ...skills().map((name) => ({
    label: `skills/${name}`,
    link: path.join(destDir, "skills", name),
    repo: path.join(root, "skills", name),
  })),
  ...agents().map((name) => ({
    label: `agents/${name}.md`,
    link: path.join(destDir, "agents", `${name}.md`),
    repo: path.join(root, "agents", `${name}.md`),
  })),
];

const missing = [];
for (const item of pairs) {
  const result = inspect(item.label, item.link, item.repo);
  if (!result.linked) {
    const dest = path.relative(path.dirname(destDir), item.link).split(path.sep).join("/");
    const isCopy = (() => {
      try {
        return !fs.lstatSync(item.link).isSymbolicLink();
      } catch {
        return false;
      }
    })();
    if (!isCopy) missing.push(`${item.label} -> ${dest}`);
  }
}

// Entries in the harness that the repo does not know about.
const foreign = [];
for (const [sub, label] of [
  ["skills", "skills"],
  ["agents", "agents"],
]) {
  const dir = path.join(destDir, sub);
  if (!fs.existsSync(dir)) continue;
  for (const entry of fs.readdirSync(dir)) {
    if (entry.startsWith(".") || entry === "README.md") continue;
    const known = pairs.some((pair) => path.basename(pair.link) === entry);
    if (!known) foreign.push(`${label}/${entry}`);
  }
}

// Link, import or ignore them — but do not print hundreds of lines by default.
if (foreign.length) {
  warnings.push(`${foreign.length} entr${foreign.length === 1 ? "y" : "ies"} in ${destDir} not in the repo (not linked, not a problem)`);
  if (args.includes("--verbose")) {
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

if (missing.length && linked.length) {
  console.log(`\nnot linked (${missing.length}):`);
  for (const item of missing) console.log(`  - ${item}`);
}

if (errors.length) {
  console.error(`\n${errors.length} error(s), ${warnings.length} warning(s), ${linked.length} healthy link(s).`);
  process.exit(1);
}
console.log(`\n${linked.length} healthy link(s), ${warnings.length} warning(s).`);
