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
import { root, rel, frontmatter, list } from "./lib/workspace.mjs";
import { exists as assetExists, names, pathOf } from "./lib/catalog.mjs";
import * as catalogueIndex from "./lib/index.mjs";
import { unknown } from "./lib/profiles.mjs";

const quiet = process.argv.includes("--quiet");
const indexFile = path.join(root, "INDEX.md");
const listed = new Set(catalogueIndex.rows().map((row) => row.path));

const catalogue = [
  ...["skill", "agent", "mcp", "plugin"].flatMap((type) =>
    names(type).map((name) => ({ type, name, path: pathOf(type, name) })),
  ),
  ...list("profiles", "file")
    .filter((file) => file.endsWith(".json"))
    .map((file) => ({ type: "profile", name: file.replace(/\.json$/, ""), path: `profiles/${file}` })),
  ...list("evals/tasks", "file")
    .filter((file) => file.endsWith(".md"))
    .map((file) => ({ type: "eval", name: file.replace(/\.md$/, ""), path: `evals/tasks/${file}` })),
];

const ctx = {
  problems: [],
  warnings: [],
  requireIndexed(assetPath) {
    if (!listed.has(assetPath)) ctx.problems.push(`${assetPath}: missing from INDEX.md`);
  },
};

/* ------------------------------------------------------------------- rules */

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
    if (!fm.description) ctx.problems.push(`${assetPath}/SKILL.md: description is required`);
    else if (fm.description.length > 1024) ctx.warnings.push(`${assetPath}: description is ${fm.description.length} chars (aim under 1024)`);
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
    if (!fm.description) ctx.problems.push(`agents/${name}.md: description is required`);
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

function evalTasks() {
  // The asset must exist and both sections must be present.
  for (const file of list(path.join("evals", "tasks"), "file").filter((f) => f.endsWith(".md"))) {
    const assetPath = `evals/tasks/${file}`;
    const full = path.join(root, assetPath);
    const text = fs.readFileSync(full, "utf8");
    const [type, asset] = String(frontmatter(full)?.asset ?? "").split("/");
    if (!asset) ctx.problems.push(`${assetPath}: frontmatter needs "asset: skills/<name>"`);
    else if (!assetExists(type === "skills" ? "skill" : "agent", asset)) {
      ctx.problems.push(`${assetPath}: unknown asset "${type}/${asset}"`);
    }
    if (!/^## Prompt\s*$/m.test(text)) ctx.problems.push(`${assetPath}: missing "## Prompt" section`);
    if (!/^## Pass criteria\s*$/m.test(text)) ctx.problems.push(`${assetPath}: missing "## Pass criteria" section`);
  }
}

function secrets() {
  // Scans what the repo ships. references/ holds vendored material, not assets.
  const SECRET = /(sk-[A-Za-z0-9]{20,}|ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY-----|xox[baprs]-[A-Za-z0-9-]{10,})/;
  const SKIP_DIRS = new Set(["node_modules", "dist", ".git", ".freebuff", "references"]);
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      if (entry.name.startsWith(".") && entry.name !== ".github") continue;
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        if (!SKIP_DIRS.has(entry.name)) walk(full);
      } else if (/\.(md|json|jsonc|mjs|js|ts|yml|yaml|sh|ps1)$/.test(entry.name)) {
        if (SECRET.test(fs.readFileSync(full, "utf8"))) ctx.problems.push(`${rel(full)}: looks like a committed credential`);
      }
    }
  };
  walk(root);
}

function envFiles() {
  for (const file of [".env", ".env.local"]) {
    if (fs.existsSync(path.join(root, file))) {
      ctx.problems.push(`${file}: secrets belong outside the repo or in *.local.json`);
    }
  }
}

/* ------------------------------------------------------------------ runner */

const rules = [
  ["skills", skills],
  ["agents", agents],
  ["mcp", mcpServers],
  ["plugins", plugins],
  ["profiles", profiles],
  ["eval tasks", evalTasks],
  ["secrets", secrets],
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

if (ctx.problems.length > 0) {
  for (const problem of ctx.problems) console.error(`✗ ${problem}`);
  console.error(`\n${ctx.problems.length} problem(s) in ${catalogue.length} asset(s).`);
  process.exit(1);
}

if (!quiet) {
  for (const warning of ctx.warnings) console.warn(`! ${warning}`);
  console.log(`✓ ${catalogue.length} asset(s) valid${ctx.warnings.length ? `, ${ctx.warnings.length} warning(s)` : ""}`);
}
