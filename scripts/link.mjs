#!/usr/bin/env node
// Link this repo's skills and agents into a harness, or import an existing harness
// directory into the repo. Dry run unless --apply is passed.
//
//   node scripts/link.mjs                      # link everything into ~/.claude
//   node scripts/link.mjs --profile web        # link one profile
//   node scripts/link.mjs --dest .claude       # link into a project-local dir
//   node scripts/link.mjs --apply
//   node scripts/link.mjs --import             # adopt ~/.claude assets into the repo
//   node scripts/link.mjs --import --apply
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import {
  root,
  rel,
  exists,
  skills,
  agents,
  readJson,
  appendIndexRow,
  descriptionOf,
} from "./lib/workspace.mjs";

const args = process.argv.slice(2);
const has = (flag) => args.includes(flag);
const value = (flag, fallback) => {
  const i = args.indexOf(flag);
  return i === -1 ? fallback : args[i + 1];
};
const fail = (message) => {
  console.error(`error: ${message}`);
  process.exit(1);
};

const apply = has("--apply");
const force = has("--force");
const sourceRoot = path.join(os.homedir(), ".claude");
const destDir = path.resolve(value("--dest", sourceRoot));
const profileName = value("--profile");
const dry = !apply;

/* ------------------------------------------------------------------ selection */

function loadProfile(name) {
  const file = path.join(root, "profiles", `${name}.json`);
  if (!fs.existsSync(file)) {
    const available = fs.existsSync(path.join(root, "profiles"))
      ? fs.readdirSync(path.join(root, "profiles")).filter((f) => f.endsWith(".json")).map((f) => f.replace(/\.json$/, ""))
      : [];
    fail(`no profile "${name}"${available.length ? ` — available: ${available.join(", ")}` : ""}`);
  }
  const parsed = readJson(file);
  if (!parsed) fail(`profiles/${name}.json is not valid JSON`);
  return parsed;
}

const pick = (available, wanted) => {
  if (!Array.isArray(wanted)) return [];
  if (wanted.includes("*")) return available;
  return available.filter((name) => wanted.includes(name));
};

function selection() {
  const allSkills = skills();
  const allAgents = agents();
  if (!profileName) return { label: "everything", skills: allSkills, agents: allAgents };

  const profile = loadProfile(profileName);
  const selected = {
    label: `profile ${profileName}`,
    skills: pick(allSkills, profile.skills),
    agents: pick(allAgents, profile.agents),
  };
  const unknown = [
    ...(profile.skills ?? []).filter((n) => n !== "*" && !allSkills.includes(n)).map((n) => `skill ${n}`),
    ...(profile.agents ?? []).filter((n) => n !== "*" && !allAgents.includes(n)).map((n) => `agent ${n}`),
  ];
  if (unknown.length) fail(`profiles/${profileName}.json references missing asset(s): ${unknown.join(", ")}`);
  return selected;
}

/* ------------------------------------------------------------------- linking  */

function linkOne({ src, dest, dir }) {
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
}

function planLinks({ label, skills: chosenSkills, agents: chosenAgents }) {
  const plan = [];
  for (const name of chosenSkills) {
    plan.push({ src: path.join(root, "skills", name), dest: path.join(destDir, "skills", name), dir: true, label });
  }
  for (const name of chosenAgents) {
    plan.push({
      src: path.join(root, "agents", `${name}.md`),
      dest: path.join(destDir, "agents", `${name}.md`),
      dir: false,
      label,
    });
  }
  return plan;
}

function report(rows) {
  if (rows.length === 0) {
    console.log("nothing selected — add a skill or agent, or check the profile");
    return;
  }
  const width = Math.max(...rows.map((r) => r.dest.length));
  for (const row of rows) {
    console.log(`${row.action.padEnd(14)} ${row.dest.padEnd(width)}  <- ${rel(row.src)}`);
  }
  const copied = rows.filter((r) => r.action === "copy").length;
  const skipped = rows.filter((r) => r.action.startsWith("skip")).length;
  if (dry) {
    console.log(`\ndry run — nothing changed. Re-run with --apply to create the links.`);
  } else {
    console.log(
      `\n${rows.length} link(s) handled${copied ? `, ${copied} copied (will drift — re-run with --force)` : ""}${skipped ? `, ${skipped} skipped` : ""}.`,
    );
  }
}

function runLink() {
  const chosen = selection();
  const plan = planLinks(chosen);
  const rows = plan.map((item) => ({
    ...item,
    action: dry ? (exists(item.dest) ? "skip (exists)" : "would link") : linkOne(item),
  }));
  console.log(`linking ${chosen.label} -> ${destDir}\n`);
  report(rows);
}

/* ------------------------------------------------------------------- import   */

function importPlan() {
  const items = [];
  const add = (type, from, target) => {
    let real = null;
    try {
      real = fs.realpathSync(from);
    } catch {
      real = null;
    }
    const name = type === "agent" ? path.basename(from).replace(/\.md$/, "") : path.basename(from);
    if (real && (real === root || real.startsWith(root + path.sep))) {
      items.push({ type, name, from, target, action: "already in repo" });
    } else if (exists(target)) {
      items.push({ type, name, from, target, action: "conflict (repo has it)" });
    } else {
      items.push({ type, name, from, target, action: "import + link" });
    }
  };

  const agentDir = path.join(sourceRoot, "agents");
  if (fs.existsSync(agentDir)) {
    for (const file of fs.readdirSync(agentDir)) {
      if (!file.endsWith(".md") || file === "README.md" || file.startsWith("_")) continue;
      add("agent", path.join(agentDir, file), path.join(root, "agents", file));
    }
  }

  const skillDir = path.join(sourceRoot, "skills");
  if (fs.existsSync(skillDir)) {
    for (const entry of fs.readdirSync(skillDir, { withFileTypes: true })) {
      if (!entry.isDirectory() || entry.name.startsWith("_") || entry.name.startsWith(".")) continue;
      add("skill", path.join(skillDir, entry.name), path.join(root, "skills", entry.name));
    }
  }

  return items;
}

function runImport() {
  const plan = importPlan();
  if (plan.length === 0) {
    console.log(`nothing to import — ${sourceRoot} has no agents or skills`);
    return;
  }

  const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
  const backupDir = path.join(sourceRoot, ".perac-backup", stamp);
  let imported = 0;

  console.log(`importing from ${sourceRoot}\n`);
  for (const item of plan) {
    if (item.action !== "import + link" || dry) {
      console.log(`${item.action.padEnd(22)} ${item.type === "agent" ? "agents/" : "skills/"}${item.name}`);
      continue;
    }
    fs.mkdirSync(path.dirname(item.target), { recursive: true });
    fs.cpSync(item.from, item.target, { recursive: true });
    fs.mkdirSync(backupDir, { recursive: true });
    fs.renameSync(item.from, path.join(backupDir, path.basename(item.from)));
    linkOne({ src: item.target, dest: item.from, dir: item.type === "skill" });
    appendIndexRow(
      item.type,
      item.name,
      `${item.type === "agent" ? "agents" : "skills"}/${path.basename(item.target)}`,
      descriptionOf(item.type, item.name) ?? "Imported from ~/.claude.",
      "claude",
    );
    imported += 1;
    console.log(`${"imported".padEnd(22)} ${item.type === "agent" ? "agents/" : "skills/"}${item.name}`);
  }

  if (dry) {
    console.log(`\ndry run — nothing changed. Re-run with --import --apply to adopt these assets.`);
    return;
  }
  console.log(`\n${imported} asset(s) imported into the repo and linked back.`);
  if (imported) {
    console.log(`originals moved to ${backupDir}`);
    console.log(`next: node scripts/check.mjs   (imported files may need frontmatter fixes)`);
  }
}

if (has("--import")) runImport();
else runLink();
