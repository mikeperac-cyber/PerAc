// The workspace rules, as data: `bin/perac check` prints them and the report draws them.
//
// These rules used to live inside check.mjs, so a page that summarized them would have
// had to re-implement all sixteen and could disagree with the command it summarizes. They
// moved here unchanged — message strings included — so one set of findings has two
// surfaces. `check.mjs --json` before and after the move is the proof it changed nothing.

import fs from "node:fs";
import path from "node:path";
import { root, rel, frontmatter, list, readJson } from "./workspace.mjs";
import { exists as assetExists, names, pathOf } from "./catalog.mjs";
import * as catalogueIndex from "./index.mjs";
import { unknown } from "./profiles.mjs";
import { names as harnessNames } from "./harness-target.mjs";
import * as evidence from "./evidence.mjs";
import { graph } from "./pipeline.mjs";

const indexFile = path.join(root, "INDEX.md");
const normal = (text) => String(text ?? "").replace(/\s+/g, " ").trim();

// Compute per run so long-lived callers (`bin/perac serve`) see live workspace edits.
const countAssets = () =>
  ["skill", "agent", "mcp", "plugin"].reduce((total, type) => total + names(type).length, 0) +
  list("profiles", "file").filter((file) => file.endsWith(".json")).length +
  list("evals/tasks", "file").filter((file) => file.endsWith(".md")).length;

// One fresh collector per findings() call: a rule that pushes must not accumulate
// across calls, or the second reader would see every problem twice.
const createContext = () => {
  const rows = catalogueIndex.rows();
  const listed = new Set(rows.map((row) => row.path));
  const indexRows = new Map(rows.map((row) => [row.path, row]));
  return {
    rows,
    listed,
    indexRows,
    assets: countAssets(),
    problems: [],
    warnings: [],
    // Closing notes: state a gap once, not per asset and not a warning on every run.
    notes: [],
    // The same finding with the rule that produced it, for the report's ranking.
    details: [],
    requireIndexed(assetPath) {
      if (!listed.has(assetPath)) ctx.problems.push(`${assetPath}: missing from INDEX.md`);
    },
  };
};

let ctx = createContext();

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
  const row = ctx.indexRows.get(assetPath);
  if (row && normal(row.description) !== normal(description)) {
    ctx.problems.push(`${assetPath}: INDEX.md description differs from frontmatter — rewrite the row to match`);
  }
}

function manifestDescription(assetPath, description, sourceLabel) {
  if (!description) return;
  const row = ctx.indexRows.get(assetPath);
  if (row && normal(row.description) !== normal(description)) {
    ctx.problems.push(`${assetPath}: INDEX.md description differs from ${sourceLabel} — rewrite the row to match`);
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
    // INDEX.md lists an agent by its file (`agents/<name>.md`), the way pathOf writes it.
    ctx.requireIndexed(pathOf("agent", name));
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
        manifestDescription(assetPath, pkg.description, "package.json");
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
    manifestDescription(assetPath, plugin.description, "plugin.json");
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
  const parts = String(asset ?? "").split("/");
  const [type, name] = parts;
  if (!asset) ctx.problems.push(`${file}: frontmatter needs "asset: skills/<name>"`);
  else if (
    parts.length !== 2 ||
    (type !== "skills" && type !== "agents") ||
    !assetExists(type === "skills" ? "skill" : "agent", name)
  ) {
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
  for (const row of ctx.rows) claimed(`INDEX.md row for ${row.path}`, row.harnesses);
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
  // The chain is read by lib/pipeline.mjs so the page can draw the same graph.
  for (const problem of graph().problems) ctx.problems.push(problem);
}

function indexTargets() {
  for (const row of ctx.rows) {
    if (!/^(skills|agents|mcp|plugins)\//.test(row.path)) continue;
    if (!fs.existsSync(path.join(root, row.path))) {
      ctx.problems.push(`INDEX.md row for ${row.path}: asset does not exist`);
    }
  }
}

function statuses() {
  // Retiring an asset used to mean deleting it. A Status column makes that reversible,
  // which only helps if a deprecated asset is not still pulled in by a profile.
  for (const row of ctx.rows) {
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
        // ctx.indexRows is the same row lookup statusFor does, without re-reading the table.
        if (ctx.indexRows.get(assetPath)?.status === "deprecated") {
          ctx.problems.push(`profiles/${file}: selects ${assetPath}, which is deprecated — remove it from the profile`);
        }
      }
    }
  }
}

function evalCoverage() {
  // An asset needs a way to prove it helps: a result, a task, or a written waiver.
  // The fifteen without a task were invisible: nothing failed, so nothing was decided.
  // evidence.coverage() is the same classification the report draws, so a waiver the
  // page counts is a waiver that silences this rule, and a result past the evidence
  // window stops counting here the same day the report names it stale.
  for (const item of evidence.coverage()) {
    if (item.state !== "none") continue;
    ctx.problems.push(
      `${item.path}: no eval task, result or waiver — add evals/tasks/<name>.md, or "evals: none" in the frontmatter`,
    );
  }
}

/* ------------------------------------------------------------------ runner */

const rules = [
  ["skills", skills],
  ["agents", agents],
  ["mcp", mcpServers],
  ["plugins", plugins],
  ["harnesses", harnesses],
  ["index", indexTargets],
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

// Rules push plain strings; the detail list pairs each one with its rule so the report
// can group "skills has three findings" without changing the strings `check` prints.
const SEVERITIES = [
  ["problems", "problem"],
  ["warnings", "warning"],
  ["notes", "note"],
];

function collect() {
  ctx = createContext();
  if (!fs.existsSync(indexFile)) {
    ctx.problems.push("INDEX.md is missing");
    ctx.details.push({ rule: "index", severity: "problem", message: "INDEX.md is missing" });
  }
  for (const [name, run] of rules) {
    const before = { problems: ctx.problems.length, warnings: ctx.warnings.length, notes: ctx.notes.length };
    try {
      run();
    } catch (error) {
      ctx.problems.push(`${name}: rule crashed (${error.message})`);
    }
    for (const [key, severity] of SEVERITIES) {
      for (let index = before[key]; index < ctx[key].length; index += 1) {
        ctx.details.push({ rule: name, severity, message: ctx[key][index] });
      }
    }
  }
  return ctx;
}

/**
 * Every rule's finding as one value: { assets, problems, warnings, notes, details }.
 *
 * `problems`, `warnings` and `notes` are finished message strings, the same ones
 * `bin/perac check` prints and `--json` serializes. `details` carries the same findings
 * as { rule, severity, message }, which is what the report ranks and groups.
 */
export function review() {
  const found = collect();
  return {
    assets: found.assets,
    problems: found.problems,
    warnings: found.warnings,
    notes: found.notes,
    details: found.details,
  };
}

/** The checker's verdict, unchanged: what `check.mjs` prints. */
export function findings() {
  const { assets, problems, warnings, notes } = review();
  return { assets, problems, warnings, notes };
}
