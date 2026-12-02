#!/usr/bin/env node
// Validate the workspace: frontmatter, names, INDEX coverage, no secrets.
// Zero dependencies. Exit code 1 on any problem.
//
//   node scripts/check.mjs
//   node scripts/check.mjs --quiet   # only print on failure
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const quiet = process.argv.includes("--quiet");
const problems = [];
const warnings = [];

const isAsset = (name) => !name.startsWith("_") && !name.startsWith(".");
const rel = (p) => path.relative(root, p).split(path.sep).join("/");

function list(dir, kind) {
  const full = path.join(root, dir);
  if (!fs.existsSync(full)) return [];
  return fs
    .readdirSync(full, { withFileTypes: true })
    .filter((entry) => (kind === "dir" ? entry.isDirectory() : entry.isFile()))
    .map((entry) => entry.name);
}

// Flat `key: value` frontmatter is all this repo uses; no YAML dependency needed.
function frontmatter(file) {
  const text = fs.readFileSync(file, "utf8");
  const match = text.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n/);
  if (!match) return null;
  const data = {};
  for (const line of match[1].split(/\r?\n/)) {
    const kv = line.match(/^([A-Za-z0-9_-]+):\s*(.*)$/);
    if (!kv) continue;
    let value = kv[2].trim();
    if (value.startsWith("#")) continue;
    if (/^(["']).*\1$/.test(value)) value = value.slice(1, -1);
    data[kv[1]] = value;
  }
  return data;
}

const indexFile = path.join(root, "INDEX.md");
const index = fs.existsSync(indexFile) ? fs.readFileSync(indexFile, "utf8") : null;
if (index === null) problems.push("INDEX.md is missing");

const catalogue = [];
const checkIndexed = (assetPath) => {
  if (index !== null && !index.includes(assetPath)) {
    problems.push(`${assetPath}: missing from INDEX.md`);
  }
};

// skills/<name>/SKILL.md
for (const name of list("skills", "dir").filter(isAsset)) {
  const file = path.join(root, "skills", name, "SKILL.md");
  catalogue.push(`skills/${name}`);
  if (!fs.existsSync(file)) {
    problems.push(`skills/${name}: missing SKILL.md`);
    continue;
  }
  const fm = frontmatter(file);
  if (!fm) {
    problems.push(`skills/${name}/SKILL.md: missing --- frontmatter block`);
    continue;
  }
  if (fm.name !== name) problems.push(`skills/${name}/SKILL.md: name "${fm.name ?? ""}" must equal folder "${name}"`);
  if (!fm.description) problems.push(`skills/${name}/SKILL.md: description is required`);
  else if (fm.description.length > 1024) warnings.push(`skills/${name}: description is ${fm.description.length} chars (aim under 1024)`);
  checkIndexed(`skills/${name}`);
}

// agents/<name>.md
// README.md documents the folder; it is not an agent definition.
for (const file of list("agents", "file").filter((f) => f.endsWith(".md") && f !== "README.md" && isAsset(f))) {
  const name = file.replace(/\.md$/, "");
  const full = path.join(root, "agents", file);
  catalogue.push(`agents/${name}`);
  const fm = frontmatter(full);
  if (!fm) {
    problems.push(`agents/${file}: missing --- frontmatter block`);
    continue;
  }
  if (fm.name !== name) problems.push(`agents/${file}: name "${fm.name ?? ""}" must equal filename "${name}"`);
  if (!fm.description) problems.push(`agents/${file}: description is required`);
  checkIndexed(`agents/${name}`);
}

// mcp/<name>/package.json + src/index.ts
for (const name of list("mcp", "dir").filter(isAsset)) {
  const dir = path.join(root, "mcp", name);
  catalogue.push(`mcp/${name}`);
  const pkgFile = path.join(dir, "package.json");
  if (!fs.existsSync(pkgFile)) {
    problems.push(`mcp/${name}: missing package.json`);
  } else {
    try {
      const pkg = JSON.parse(fs.readFileSync(pkgFile, "utf8"));
      if (!pkg.name) problems.push(`mcp/${name}/package.json: name is required`);
      if (!pkg.version) problems.push(`mcp/${name}/package.json: version is required`);
      if (!pkg.scripts?.build) warnings.push(`mcp/${name}/package.json: no build script`);
    } catch (error) {
      problems.push(`mcp/${name}/package.json: invalid JSON (${error.message})`);
    }
  }
  if (!fs.existsSync(path.join(dir, "src", "index.ts"))) problems.push(`mcp/${name}: missing src/index.ts`);
  if (!fs.existsSync(path.join(dir, "README.md"))) warnings.push(`mcp/${name}: missing README.md (document its tools)`);
  checkIndexed(`mcp/${name}`);
}

// plugins/<name>/plugin.json
for (const name of list("plugins", "dir").filter(isAsset)) {
  const dir = path.join(root, "plugins", name);
  const manifest = path.join(dir, "plugin.json");
  catalogue.push(`plugins/${name}`);
  checkIndexed(`plugins/${name}`);
  if (!fs.existsSync(manifest)) {
    problems.push(`plugins/${name}: missing plugin.json`);
    continue;
  }
  let plugin;
  try {
    plugin = JSON.parse(fs.readFileSync(manifest, "utf8"));
  } catch (error) {
    problems.push(`plugins/${name}/plugin.json: invalid JSON (${error.message})`);
    continue;
  }
  if (plugin.name !== name) problems.push(`plugins/${name}/plugin.json: name "${plugin.name ?? ""}" must equal folder "${name}"`);
  if (!plugin.version) problems.push(`plugins/${name}/plugin.json: version is required`);
  for (const key of ["skills", "agents", "mcp"]) {
    for (const entry of plugin[key] ?? []) {
      if (!fs.existsSync(path.join(root, entry))) problems.push(`plugins/${name}/plugin.json: ${key} entry "${entry}" does not exist`);
    }
  }
}

// profiles/<name>.json — every listed name must resolve ("*" means everything).
const assetExists = (type, name) => {
  if (type === "skills") return fs.existsSync(path.join(root, "skills", name, "SKILL.md"));
  if (type === "agents") return fs.existsSync(path.join(root, "agents", `${name}.md`));
  if (type === "mcp") return fs.existsSync(path.join(root, "mcp", name, "package.json"));
  return false;
};

for (const file of list("profiles", "file").filter((f) => f.endsWith(".json") && isAsset(f))) {
  const full = path.join(root, "profiles", file);
  catalogue.push(`profiles/${file}`);
  let profile;
  try {
    profile = JSON.parse(fs.readFileSync(full, "utf8"));
  } catch (error) {
    problems.push(`profiles/${file}: invalid JSON (${error.message})`);
    continue;
  }
  if (!profile.description) warnings.push(`profiles/${file}: a description helps pick between profiles`);
  for (const key of ["skills", "agents", "mcp"]) {
    for (const name of profile[key] ?? []) {
      if (name === "*") continue;
      if (!assetExists(key, name)) problems.push(`profiles/${file}: ${key} entry "${name}" does not exist`);
    }
  }
}

// evals/tasks/<name>.md — the asset must exist and both sections must be present.
for (const file of list(path.join("evals", "tasks"), "file").filter((f) => f.endsWith(".md") && isAsset(f))) {
  const full = path.join(root, "evals", "tasks", file);
  catalogue.push(`evals/tasks/${file}`);
  const text = fs.readFileSync(full, "utf8");
  const [type, asset] = String(frontmatter(full)?.asset ?? "").split("/");
  if (!asset) problems.push(`evals/tasks/${file}: frontmatter needs "asset: skills/<name>"`);
  else if (!assetExists(type, asset)) problems.push(`evals/tasks/${file}: unknown asset "${type}/${asset}"`);
  if (!/^## Prompt\s*$/m.test(text)) problems.push(`evals/tasks/${file}: missing "## Prompt" section`);
  if (!/^## Pass criteria\s*$/m.test(text)) problems.push(`evals/tasks/${file}: missing "## Pass criteria" section`);
}

// Secrets and local-only files.
const SECRET = /(sk-[A-Za-z0-9]{20,}|ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY-----|xox[baprs]-[A-Za-z0-9-]{10,})/;
const SKIP_DIRS = new Set(["node_modules", "dist", ".git", ".freebuff", "references"]);
function walk(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.name.startsWith(".") && entry.name !== ".github") continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (!SKIP_DIRS.has(entry.name)) walk(full);
    } else if (/\.(md|json|jsonc|mjs|js|ts|yml|yaml|sh|ps1)$/.test(entry.name)) {
      const text = fs.readFileSync(full, "utf8");
      if (SECRET.test(text)) problems.push(`${rel(full)}: looks like a committed credential`);
    }
  }
}
walk(root);

for (const file of [".env", ".env.local"]) {
  if (fs.existsSync(path.join(root, file))) problems.push(`${file}: secrets belong outside the repo or in *.local.json`);
}

if (problems.length > 0) {
  for (const problem of problems) console.error(`✗ ${problem}`);
  console.error(`\n${problems.length} problem(s) in ${catalogue.length} asset(s).`);
  process.exit(1);
}

if (!quiet) {
  for (const warning of warnings) console.warn(`! ${warning}`);
  console.log(`✓ ${catalogue.length} asset(s) valid${warnings.length ? `, ${warnings.length} warning(s)` : ""}`);
}
