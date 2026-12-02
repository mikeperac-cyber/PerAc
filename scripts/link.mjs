#!/usr/bin/env node
// Link this repo's skills and agents into a harness. Dry run unless --apply is passed.
//
//   node scripts/link.mjs            # show what would happen
//   node scripts/link.mjs --apply    # create the links
//   node scripts/link.mjs --apply --force
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const apply = process.argv.includes("--apply");
const force = process.argv.includes("--force");
const home = os.homedir();

// Add a harness here to make its skills/agents point at this repo.
const targets = [
  {
    label: "claude",
    skills: path.join(home, ".claude", "skills"),
    agents: path.join(home, ".claude", "agents"),
  },
];

const isAsset = (name) => !name.startsWith("_") && !name.startsWith(".");

const list = (dir, kind) => {
  const full = path.join(root, dir);
  if (!fs.existsSync(full)) return [];
  const entries = fs.readdirSync(full, { withFileTypes: true });
  return entries
    .filter((entry) => (kind === "dir" ? entry.isDirectory() : entry.isFile()))
    .map((entry) => entry.name)
    .filter((name) => isAsset(name.replace(/\.md$/, "")));
};

const plan = [];
for (const target of targets) {
  for (const name of list("skills", "dir")) {
    plan.push({
      label: target.label,
      src: path.join(root, "skills", name),
      dest: path.join(target.skills, name),
      dir: true,
    });
  }
  for (const file of list("agents", "file").filter((name) => name.endsWith(".md") && name !== "README.md")) {
    plan.push({
      label: target.label,
      src: path.join(root, "agents", file),
      dest: path.join(target.agents, file),
      dir: false,
    });
  }
}

const exists = (p) => {
  try {
    fs.lstatSync(p);
    return true;
  } catch {
    return false;
  }
};

const linkOne = ({ src, dest, dir }) => {
  if (exists(dest)) {
    if (force && fs.lstatSync(dest).isSymbolicLink()) {
      fs.unlinkSync(dest);
    } else {
      return "skip (exists)";
    }
  }
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  try {
    // Windows: junctions for directories need no elevation.
    fs.symlinkSync(src, dest, dir ? "junction" : "file");
    return "symlink";
  } catch {
    if (!dir) {
      try {
        fs.linkSync(src, dest);
        return "hardlink";
      } catch {
        /* fall through to copy */
      }
    }
    fs.cpSync(src, dest, { recursive: true });
    return "copy";
  }
};

if (plan.length === 0) {
  console.log("nothing to link — add a skill or agent first");
  process.exit(0);
}

const results = [];
for (const item of plan) {
  const action = apply ? linkOne(item) : exists(item.dest) ? "skip (exists)" : "would link";
  results.push({ ...item, action });
}

const width = Math.max(...results.map((r) => r.dest.length));
for (const row of results) {
  console.log(`${row.label}  ${row.action.padEnd(14)} ${row.dest.padEnd(width)}  <- ${path.relative(root, row.src)}`);
}

const copied = results.filter((r) => r.action === "copy").length;
const skipped = results.filter((r) => r.action.startsWith("skip")).length;
if (!apply) {
  console.log("\ndry run — nothing changed. Re-run with --apply to create the links.");
} else {
  console.log(`\n${results.length} link(s) handled${copied ? `, ${copied} copied (will drift)` : ""}${skipped ? `, ${skipped} skipped` : ""}.`);
}
