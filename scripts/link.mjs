#!/usr/bin/env node
// Link this repo's skills and agents into a harness, or import an existing harness
// directory into the repo. Dry run unless --apply is passed.
//
//   node scripts/link.mjs                      # link everything into ~/.claude
//   node scripts/link.mjs --target codex        # link into ~/.codex
//   node scripts/link.mjs --profile web         # link one profile
//   node scripts/link.mjs --dest .claude        # link into a project-local dir
//   node scripts/link.mjs --apply
//   node scripts/link.mjs --import              # adopt ~/.claude assets into the repo
//   node scripts/link.mjs --import --apply
import fs from "node:fs";
import path from "node:path";
import { root, rel, exists, inside, descriptionOf } from "./lib/workspace.mjs";
import { names, pathOf } from "./lib/catalog.mjs";
import * as catalogueIndex from "./lib/index.mjs";
import * as profiles from "./lib/profiles.mjs";
import { baseFor, resolveAsset, target } from "./lib/harness-target.mjs";
import { parseOrExit } from "./lib/cli.mjs";

const SPEC = {
  name: "scripts/link.mjs",
  summary: "Link this repo's skills and agents into a harness, or import a harness directory into the repo. Dry run unless --apply.",
  flags: ["apply", "force", "import"],
  options: {
    target: { label: "<claude|codex>", default: "claude" },
    profile: { label: "<name>" },
    dest: { label: "<path>" },
  },
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const apply = args.flags.apply;
const force = args.flags.force;
const importing = args.flags.import;
const targetName = args.options.target;
const dry = !apply;

const fail = (message) => {
  console.error(`error: ${message}`);
  process.exit(1);
};

let destDir;
try {
  target(targetName);
  destDir = baseFor(targetName, args.options.dest);
} catch (error) {
  fail(error.message);
}

/* ------------------------------------------------------------------ selection */

function selection() {
  let label = "everything";
  let chosenSkills = names("skill");
  let chosenAgents = names("agent");

  if (args.options.profile) {
    let profile;
    try {
      profile = profiles.load(args.options.profile);
    } catch (error) {
      fail(error.message);
    }
    const broken = profiles.unknown(profile);
    if (broken.length) fail(`profiles/${args.options.profile}.json references missing asset(s): ${broken.join(", ")}`);
    label = `profile ${args.options.profile}`;
    chosenSkills = profiles.select(profile, "skill");
    chosenAgents = profiles.select(profile, "agent");
  }

  // A row's Harnesses column says where an asset belongs; the rest is skipped here
  // rather than linked into a harness that cannot load it.
  const keep = (type, picked) => {
    const kept = [];
    const skipped = [];
    for (const name of picked) {
      if (catalogueIndex.supports(targetName, pathOf(type, name))) kept.push(name);
      else skipped.push(name);
    }
    return { kept, skipped };
  };
  const skills = keep("skill", chosenSkills);
  const agents = keep("agent", chosenAgents);

  return {
    label,
    skills: skills.kept,
    agents: agents.kept,
    skipped: [...skills.skipped, ...agents.skipped],
  };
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

function planLinks({ skills: chosenSkills, agents: chosenAgents }) {
  return [
    ...chosenSkills.map((name) => ({
      ...resolveAsset(targetName, "skill", name, args.options.dest),
      src: path.join(root, "skills", name),
    })),
    ...chosenAgents.map((name) => ({
      ...resolveAsset(targetName, "agent", name, args.options.dest),
      src: path.join(root, "agents", `${name}.md`),
    })),
  ];
}

function report(rows) {
  if (rows.length === 0) {
    console.log("nothing selected — add a skill or agent, or check the profile");
    return;
  }
  const width = Math.max(...rows.map((row) => row.dest.length));
  for (const row of rows) {
    console.log(`${row.action.padEnd(14)} ${row.dest.padEnd(width)}  <- ${rel(row.src)}`);
  }
  const copied = rows.filter((row) => row.action === "copy").length;
  const skipped = rows.filter((row) => row.action.startsWith("skip")).length;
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
  const rows = planLinks(chosen).map((item) => ({
    ...item,
    action: dry ? (exists(item.dest) ? "skip (exists)" : "would link") : linkOne(item),
  }));
  console.log(`linking ${chosen.label} -> ${destDir} (${targetName})\n`);
  report(rows);
  if (chosen.skipped.length) {
    console.log(
      `\nskipped (INDEX.md does not list them for ${targetName}): ${chosen.skipped.join(", ")}`,
    );
  }
}

/* ------------------------------------------------------------------- import   */

function importPlan() {
  const items = [];
  const add = (type, from, to) => {
    let real = null;
    try {
      real = fs.realpathSync(from);
    } catch {
      real = null;
    }
    const name = type === "agent" ? path.basename(from).replace(/\.md$/, "") : path.basename(from);
    if (real && inside(real)) {
      items.push({ type, name, from, target: to, action: "already in repo" });
    } else if (exists(to)) {
      items.push({ type, name, from, target: to, action: "conflict (repo has it)" });
    } else {
      items.push({ type, name, from, target: to, action: "import + link" });
    }
  };

  const agentDir = path.join(destDir, "agents");
  if (fs.existsSync(agentDir)) {
    for (const file of fs.readdirSync(agentDir)) {
      if (!file.endsWith(".md") || file === "README.md" || file.startsWith("_")) continue;
      add("agent", path.join(agentDir, file), path.join(root, "agents", file));
    }
  }

  const skillDir = path.join(destDir, "skills");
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
    console.log(`nothing to import — ${destDir} has no agents or skills`);
    return;
  }

  const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
  const backupDir = path.join(destDir, ".perac-backup", stamp);
  let imported = 0;

  console.log(`importing from ${destDir}\n`);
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
    catalogueIndex.appendRow({
      type: item.type,
      name: item.name,
      path: `${item.type === "agent" ? "agents" : "skills"}/${path.basename(item.target)}`,
      description: descriptionOf(item.type, item.name) ?? "Imported from the harness.",
      harnesses: targetName,
    });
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

if (importing) runImport();
else runLink();
