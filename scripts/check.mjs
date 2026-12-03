#!/usr/bin/env node
// Validate the workspace: frontmatter, names, INDEX coverage, no secrets.
// Zero dependencies. Exit code 1 on any problem.
//
//   node scripts/check.mjs
//   node scripts/check.mjs --quiet   # only print on failure
//
// Each area is a rule with its own name and run(ctx) instead of a wall of inline
// branches in one 200-line body. Adding a rule means adding one function here; the
// shared reader in lib/workspace.mjs stays the only frontmatter parser.
import fs from "node:fs";
import path from "node:path";
import { root, rel, frontmatter, list, readJson } from "./lib/workspace.mjs";
import { exists as assetExists, names, pathOf } from "./lib/catalog.mjs";
import * as catalogueIndex from "./lib/index.mjs";
import { unknown } from "./lib/profiles.mjs";
import { names as harnessNames } from "./lib/harness-target.mjs";
import * as evidence from "./lib/evidence.mjs";

const quiet = process.argv.includes("--quiet");
// --json is for editors and hooks: same findings, scraped without prose.
const json = process.argv.includes("--json");
const indexFile = path.join(root, "INDEX.md");
const listed = new Set(catalogueIndex.rows().map((row) => row.path));
const indexRows = new Map(catalogueIndex.rows().map((row) => [row.path, row]));
const normal = (text) => String(text ?? "").replace(/\s+/g, " ").trim();

// Only the total is printed; the rules below validate the rows themselves.
const assetCount =
  ["skill", "agent", "mcp", "plugin"].reduce((total, type) => total + names(type).length, 0) +
  list("profiles", "file").filter((file) => file.endsWith(".json")).length +
  list("evals/tasks", "file").filter((file) => file.endsWith(".md")).length;

const ctx = {
  problems: [],
  warnings: [],
  // Closing notes: state a gap once, not per asset and not a warning on every run.
  notes: [],
  requireIndexed(assetPath) {
    if (!listed.has(assetPath)) ctx.problems.push(`${assetPath}: missing from INDEX.md`);
  },
};

/* ------------------------------------------------------------------- rules */

// The description is the routing signal, and it is stored twice: the frontmatter the
// harness reads, and the INDEX row a human reads. Nothing compared them, so a row could
// describe a skill that no longer exists in that form.
function routingDescription(assetPath, description) {
  if (!description) {
    ctx.problems.push(`${assetPath}: description is required`);
    return;
  }
  if (!/^Use when/i.test(description)) {
    ctx.problems.push(`${assetPath}: description must start with "Use when" — it is the routing signal`);
  }
  const row = indexRows.get(assetPath);
  if (row && normal(row.description) !== normal(description)) {
    ctx.problems.push(`${assetPath}: INDEX.md description differs from frontmatter — rewrite the row to match`);
  }
}

function skills() {
  for (const name of names("skill")) {
    const assetPath = `skills/${name}`;
    ctx.requireIndexed(assetPath);
    const file = path.join(root, assetPath, "SKILL.md");
    if (!fs.existsSync(file)) {
      ctx.problems.push(`${assetPath}: missing SKILL.md`);
      continue;
    }
    const fm = frontmatter(file);
    if (!fm) {
      ctx.problems.push(`${assetPath}/SKILL.md: missing --- frontmatter block`);
      continue;
    }
    if (fm.name !== name) ctx.problems.push(`${assetPath}/SKILL.md: name "${fm.name ?? ""}" must equal folder "${name}"`);
    routingDescription(assetPath, fm.description);
    if (fm.description && fm.description.length > 1024) ctx.warnings.push(`${assetPath}: description is ${fm.description.length} chars (aim under 1024)`);
  }
}

function agents() {
  // README.md documents the folder; it is not an agent definition.
  for (const name of names("agent")) {
    const assetPath = `agents/${name}`;
    ctx.requireIndexed(assetPath);
    const fm = frontmatter(path.join(root, "agents", `${name}.md`));
    if (!fm) {
      ctx.problems.push(`agents/${name}.md: missing --- frontmatter block`);
      continue;
    }
    if (fm.name !== name) ctx.problems.push(`agents/${name}.md: name "${fm.name ?? ""}" must equal filename "${name}"`);
    routingDescription(`agents/${name}.md`, fm.description);
  }
}

function mcpServers() {
  for (const name of names("mcp")) {
    const assetPath = `mcp/${name}`;
    const dir = path.join(root, assetPath);
    ctx.requireIndexed(assetPath);
    const pkgFile = path.join(dir, "package.json");
    if (!fs.existsSync(pkgFile)) {
      ctx.problems.push(`${assetPath}: missing package.json`);
    } else {
      try {
        const pkg = JSON.parse(fs.readFileSync(pkgFile, "utf8"));
        if (!pkg.name) ctx.problems.push(`${assetPath}/package.json: name is required`);
        if (!pkg.version) ctx.problems.push(`${assetPath}/package.json: version is required`);
        if (!pkg.scripts?.build) ctx.warnings.push(`${assetPath}/package.json: no build script`);
      } catch (error) {
        ctx.problems.push(`${assetPath}/package.json: invalid JSON (${error.message})`);
      }
    }
    if (!fs.existsSync(path.join(dir, "src", "index.ts"))) ctx.problems.push(`${assetPath}: missing src/index.ts`);
    if (!fs.existsSync(path.join(dir, "README.md"))) ctx.warnings.push(`${assetPath}: missing README.md (document its tools)`);
  }
}

function plugins() {
  for (const name of names("plugin")) {
    const assetPath = `plugins/${name}`;
    const manifest = path.join(root, assetPath, "plugin.json");
    ctx.requireIndexed(assetPath);
    if (!fs.existsSync(manifest)) {
      ctx.problems.push(`${assetPath}: missing plugin.json`);
      continue;
    }
    let plugin;
    try {
      plugin = JSON.parse(fs.readFileSync(manifest, "utf8"));
    } catch (error) {
      ctx.problems.push(`${assetPath}/plugin.json: invalid JSON (${error.message})`);
      continue;
    }
    if (plugin.name !== name) ctx.problems.push(`${assetPath}/plugin.json: name "${plugin.name ?? ""}" must equal folder "${name}"`);
    if (!plugin.version) ctx.problems.push(`${assetPath}/plugin.json: version is required`);
    for (const key of ["skills", "agents", "mcp"]) {
      for (const entry of plugin[key] ?? []) {
        if (!fs.existsSync(path.join(root, entry))) {
          ctx.problems.push(`${assetPath}/plugin.json: ${key} entry "${entry}" does not exist`);
        }
      }
    }
  }
}

function profiles() {
  // Every listed name must resolve ("*" means everything).
  for (const file of list("profiles", "file").filter((f) => f.endsWith(".json"))) {
    const assetPath = `profiles/${file}`;
    let profile;
    try {
      profile = JSON.parse(fs.readFileSync(path.join(root, assetPath), "utf8"));
    } catch (error) {
      ctx.problems.push(`${assetPath}: invalid JSON (${error.message})`);
      continue;
    }
    if (!profile.description) ctx.warnings.push(`${assetPath}: a description helps pick between profiles`);
    for (const problem of unknown(profile)) ctx.problems.push(`${assetPath}: ${problem}`);
  }
}

// A task and a result point at their asset the same way: one check, one message.
function evalAsset(file, asset) {
  const [type, name] = String(asset ?? "").split("/");
  if (!asset) ctx.problems.push(`${file}: frontmatter needs "asset: skills/<name>"`);
  else if (!assetExists(type === "skills" ? "skill" : "agent", name)) {
    ctx.problems.push(`${file}: unknown asset "${asset}"`);
  }
}

function evalTasks() {
  // The asset must exist and both sections must be present.
  for (const file of list(path.join("evals", "tasks"), "file").filter((f) => f.endsWith(".md"))) {
    const assetPath = `evals/tasks/${file}`;
    const full = path.join(root, assetPath);
    const text = fs.readFileSync(full, "utf8");
    evalAsset(assetPath, frontmatter(full)?.asset);
    if (!/^## Prompt\s*$/m.test(text)) ctx.problems.push(`${assetPath}: missing "## Prompt" section`);
    if (!/^## Pass criteria\s*$/m.test(text)) ctx.problems.push(`${assetPath}: missing "## Pass criteria" section`);
  }
}

function secrets() {
  // Scans what the repo ships (walkRepo already skips references/, which is vendored).
  const SECRET = /(sk-[A-Za-z0-9]{20,}|ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY-----|xox[baprs]-[A-Za-z0-9-]{10,})/;
  const SCANNED = /\.(md|json|jsonc|mjs|js|ts|yml|yaml|sh|ps1)$/;
  walkRepo((full, name) => {
    if (!SCANNED.test(name)) return;
    if (SECRET.test(fs.readFileSync(full, "utf8"))) ctx.problems.push(`${rel(full)}: looks like a committed credential`);
  });
}

function envFiles() {
  for (const file of [".env", ".env.local"]) {
    if (fs.existsSync(path.join(root, file))) {
      ctx.problems.push(`${file}: secrets belong outside the repo or in *.local.json`);
    }
  }
}

function harnesses() {
  // The Harnesses column is routing data: a name that is not a harness would silently
  // stop an asset from being linked anywhere.
  const known = new Set(harnessNames);
  const claimed = (assetPath, value) => {
    for (const name of String(value ?? "")
      .split(",")
      .map((part) => part.trim().toLowerCase())
      .filter(Boolean)) {
      if (name === "—" || name === "-") continue;
      if (!known.has(name)) {
        ctx.problems.push(`${assetPath}: unknown harness "${name}" — expected ${harnessNames.join(" or ")}`);
      }
    }
  };
  for (const row of catalogueIndex.rows()) claimed(`INDEX.md row for ${row.path}`, row.harnesses);
  for (const name of names("plugin")) {
    const manifest = path.join(root, "plugins", name, "plugin.json");
    claimed(`plugins/${name}/plugin.json`, (readJson(manifest, {})?.harnesses ?? []).join(","));
  }
}

// One walk of the shipped files for every rule below: build output and vendored
// references are skipped once, here, rather than again inside each rule.
const SCAN_SKIP = new Set(["node_modules", "dist", ".git", ".freebuff", "references"]);
function walkRepo(visit) {
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      if (entry.name.startsWith(".") && entry.name !== ".github") continue;
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        if (!SCAN_SKIP.has(entry.name)) walk(full);
      } else {
        visit(full, entry.name);
      }
    }
  };
  walk(root);
}

// Text the machine-path rule reads.
const TEXT_FILES = /\.(md|json|jsonc|mjs|js|ts|yml|yaml|sh|ps1|toml|txt)$/;

function machinePaths() {
  // conventions.md promises no machine-specific absolute paths, but nothing read them.
  const windowsHome = /[A-Za-z]:\\Users\\[A-Za-z0-9._-]+/;
  const unixHome = /\/(?:Users|home)\/[A-Za-z0-9._-]{2,}\//;
  walkRepo((full, name) => {
    if (!TEXT_FILES.test(name)) return;
    const line = fs
      .readFileSync(full, "utf8")
      .split(/\r?\n/)
      .find((candidate) => windowsHome.test(candidate) || unixHome.test(candidate));
    if (line) ctx.problems.push(`${rel(full)}: machine-specific absolute path — use ~ or <path to repo>`);
  });
}

function localOverrides() {
  // *.local.json is gitignored so a machine can override config; a committed one defeats it.
  walkRepo((full, name) => {
    if (name.endsWith(".local.json")) {
      ctx.problems.push(`${rel(full)}: local override in the repo — it is meant to stay untracked`);
    }
  });
}

function crossReferences() {
  // A skill names the next asset in the pipeline by path; a rename would break it silently.
  const dirs = { skills: "skill", agents: "agent", mcp: "mcp", plugins: "plugin" };
  const reference = /\b(skills|agents|mcp|plugins)\/([a-z0-9][a-z0-9-]*)/g;
  for (const assetPath of [
    ...names("skill").map((name) => `skills/${name}/SKILL.md`),
    ...names("agent").map((name) => `agents/${name}.md`),
  ]) {
    const text = fs.readFileSync(path.join(root, assetPath), "utf8");
    for (const [, dir, name] of text.matchAll(reference)) {
      if (!assetExists(dirs[dir], name)) {
        ctx.problems.push(`${assetPath}: references ${dir}/${name}, which does not exist`);
      }
    }
  }
}

function evalEvidence() {
  // The eval README promises a recorded result for a skill change; nothing read them.
  // One loop: a result is one row, whether it is checked for its asset or its run.
  // The skeleton writes placeholders: an unfilled one is not a recorded run.
  const filled = (value) => Boolean(value) && !value.trim().startsWith("<");
  for (const result of evidence.results()) {
    evalAsset(result.file, result.asset);
    if (!filled(result.model)) ctx.problems.push(`${result.file}: frontmatter needs "model:" — a result cannot be compared without it`);
    if (!filled(result.harness)) ctx.problems.push(`${result.file}: frontmatter needs "harness:" — the same model in a different harness is a different result`);
  }
  // One closing note rather than a warning per run: --quiet (the edit hook) stays silent.
  const pending = evidence.tasksWithoutResults();
  if (pending.length) {
    const noun = pending.length === 1 ? "task has" : "tasks have";
    ctx.notes.push(
      `${pending.length} eval ${noun} no recorded result yet (${pending.join(", ")}) — node scripts/evals.mjs record <task>`,
    );
  }
}

function pipeline() {
  // Each skill names the next step by path, so the ordering is data. Nothing checked
  // it: a skill with two next steps, or one that never reaches the end, was just prose.
  const successors = new Map();
  const referenced = new Set();
  for (const name of names("skill")) {
    const assetPath = `skills/${name}`;
    const text = fs.readFileSync(path.join(root, assetPath, "SKILL.md"), "utf8");
    // A path that does not exist is crossReferences' finding; following it here would
    // report the same typo twice, once as a step and once as a missing asset.
    const next = [...text.matchAll(/Next in the pipeline:\s*`(skills\/[a-z0-9-]+)`/g)]
      .map((match) => match[1])
      .filter((target) => assetExists("skill", target.slice("skills/".length)));
    if (next.length > 1) {
      ctx.problems.push(`${assetPath}: names ${next.length} next steps — one successor per skill`);
    }
    successors.set(assetPath, next[0] ?? null);
    if (next[0]) referenced.add(next[0]);
  }

  // A skill is in the pipeline when it names a next step or is named as one.
  const members = [...successors.keys()].filter((assetPath) => successors.get(assetPath) || referenced.has(assetPath));
  if (members.length === 0) return;
  const ends = members.filter((assetPath) => !successors.get(assetPath));
  if (ends.length === 0) {
    ctx.problems.push("skills/: the pipeline never ends — every skill names a next step, so none finishes it");
    return;
  }
  if (ends.length > 1) {
    ctx.problems.push(`skills/: ${ends.length} skills name no next step (${ends.join(", ")}) — exactly one end expected`);
    return;
  }
  // Every member must reach the end: a cycle or a dead branch leaves work unfinished.
  const reaches = new Set([ends[0]]);
  for (let changed = true; changed; ) {
    changed = false;
    for (const member of members) {
      if (reaches.has(member)) continue;
      const next = successors.get(member);
      if (next && reaches.has(next)) {
        reaches.add(member);
        changed = true;
      }
    }
  }
  const stranded = members.filter((assetPath) => !reaches.has(assetPath));
  if (stranded.length) {
    ctx.problems.push(`skills/: never reaches ${ends[0]} — ${stranded.join(", ")} (a cycle or a missing step)`);
  }
}

function statuses() {
  // Retiring an asset used to mean deleting it. A Status column makes that reversible,
  // which only helps if a deprecated asset is not still pulled in by a profile.
  for (const row of catalogueIndex.rows()) {
    if (!catalogueIndex.STATUSES.includes(row.status)) {
      ctx.problems.push(
        `INDEX.md row for ${row.path}: unknown status "${row.status}" — expected ${catalogueIndex.STATUSES.join(", ")}`,
      );
    }
  }
  const keys = { skills: "skill", agents: "agent", mcp: "mcp" };
  for (const file of list("profiles", "file").filter((entry) => entry.endsWith(".json"))) {
    const profile = readJson(path.join(root, "profiles", file));
    for (const [key, type] of Object.entries(keys)) {
      for (const name of Array.isArray(profile?.[key]) ? profile[key] : []) {
        if (name === "*") continue;
        const assetPath = pathOf(type, name);
        // indexRows is the same row lookup statusFor does, without re-reading the table.
        if (indexRows.get(assetPath)?.status === "deprecated") {
          ctx.problems.push(`profiles/${file}: selects ${assetPath}, which is deprecated — remove it from the profile`);
        }
      }
    }
  }
}

function evalCoverage() {
  // An asset needs a way to prove it helps: a result, a task, or a written waiver.
  // The fifteen without a task were invisible: nothing failed, so nothing was decided.
  const recorded = evidence.assetPaths();
  const tasked = evidence.taskedAssets();
  for (const type of ["skill", "agent"]) {
    for (const name of names(type)) {
      const assetPath = pathOf(type, name);
      if (recorded.has(assetPath) || tasked.has(assetPath)) continue;
      const entry = type === "skill" ? path.join(root, "skills", name, "SKILL.md") : path.join(root, "agents", `${name}.md`);
      if (String(frontmatter(entry)?.evals ?? "").trim().toLowerCase() === "none") continue;
      ctx.problems.push(
        `${assetPath}: no eval task, result or waiver — add evals/tasks/<name>.md, or "evals: none" in the frontmatter`,
      );
    }
  }
}

/* ------------------------------------------------------------------ runner */

const rules = [
  ["skills", skills],
  ["agents", agents],
  ["mcp", mcpServers],
  ["plugins", plugins],
  ["harnesses", harnesses],
  ["profiles", profiles],
  ["eval tasks", evalTasks],
  ["eval evidence", evalEvidence],
  ["cross-references", crossReferences],
  ["pipeline", pipeline],
  ["status", statuses],
  ["eval coverage", evalCoverage],
  ["secrets", secrets],
  ["machine paths", machinePaths],
  ["local overrides", localOverrides],
  ["env files", envFiles],
];

if (!fs.existsSync(indexFile)) ctx.problems.push("INDEX.md is missing");
for (const [name, run] of rules) {
  try {
    run();
  } catch (error) {
    ctx.problems.push(`${name}: rule crashed (${error.message})`);
  }
}

if (json) {
  console.log(
    JSON.stringify(
      { ok: ctx.problems.length === 0, assets: assetCount, problems: ctx.problems, warnings: ctx.warnings, notes: ctx.notes },
      null,
      2,
    ),
  );
  process.exit(ctx.problems.length > 0 ? 1 : 0);
}

if (ctx.problems.length > 0) {
  for (const problem of ctx.problems) console.error(`✗ ${problem}`);
  console.error(`\n${ctx.problems.length} problem(s) in ${assetCount} asset(s).`);
  process.exit(1);
}

if (!quiet) {
  for (const warning of ctx.warnings) console.warn(`! ${warning}`);
  console.log(`✓ ${assetCount} asset(s) valid${ctx.warnings.length ? `, ${ctx.warnings.length} warning(s)` : ""}`);
  // The evidence gap is a standing state, not a problem: one line, at the end.
  for (const note of ctx.notes) console.log(`\n${note}`);
}
