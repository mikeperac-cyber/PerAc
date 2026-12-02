import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
export const rel = (p) => path.relative(root, p).split(path.sep).join("/");

export const isAsset = (name) =>
  !name.startsWith("_") && !name.startsWith(".") && name !== "README.md";

export const list = (dir, kind) => {
  const full = path.join(root, dir);
  if (!fs.existsSync(full)) return [];
  const wantDir = kind === "dir";
  return fs
    .readdirSync(full, { withFileTypes: true })
    .filter((entry) => (wantDir ? entry.isDirectory() : entry.isFile()))
    .map((entry) => entry.name)
    .filter(isAsset);
};

export const skills = () => list("skills", "dir");
export const agentFiles = () => list("agents", "file").filter((f) => f.endsWith(".md"));
export const agents = () => agentFiles().map((f) => f.replace(/\.md$/, ""));
export const mcps = () => list("mcp", "dir");
export const plugins = () => list("plugins", "dir");

// Flat `key: value` frontmatter only — no YAML dependency.
export function frontmatter(file) {
  let text;
  try {
    text = fs.readFileSync(file, "utf8");
  } catch {
    return null;
  }
  const match = text.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n/);
  if (!match) return null;
  const data = {};
  for (const line of match[1].split(/\r?\n/)) {
    const kv = line.match(/^([A-Za-z0-9_-]+):\s*(.*)$/);
    if (!kv) continue;
    let value = kv[2].trim();
    if (!value || value.startsWith("#")) continue;
    if (/^(["']).*\1$/.test(value)) value = value.slice(1, -1);
    data[kv[1]] = value;
  }
  return data;
}

export function descriptionOf(type, name) {
  if (type === "skill") return frontmatter(path.join(root, "skills", name, "SKILL.md"))?.description;
  if (type === "agent") return frontmatter(path.join(root, "agents", `${name}.md`))?.description;
  const file = type === "mcp" ? path.join(root, "mcp", name, "package.json") : path.join(root, "plugins", name, "plugin.json");
  try {
    return JSON.parse(fs.readFileSync(file, "utf8")).description;
  } catch {
    return undefined;
  }
}

export function readJson(file, fallback = undefined) {
  try {
    return JSON.parse(fs.readFileSync(file, "utf8"));
  } catch {
    return fallback;
  }
}

const INDEX_HEADER = "| Type | Name | Path | What it's for | Harnesses |";

// Append a catalogue row unless the asset path is already listed.
export function appendIndexRow(type, name, assetPath, description, harnesses = "claude") {
  const file = path.join(root, "INDEX.md");
  const current = fs.existsSync(file) ? fs.readFileSync(file, "utf8") : `${INDEX_HEADER}\n| --- | --- | --- | --- | --- |\n`;
  if (current.includes(`| ${assetPath} |`) || current.includes(` ${assetPath} `)) return false;
  const clean = String(description ?? "TODO: one sentence on what this is and when to use it.").replace(/\|/g, "\\|");
  const row = `| ${type} | ${name} | ${assetPath} | ${clean} | ${harnesses} |`;
  const next = current.endsWith("\n") ? `${current}${row}\n` : `${current}\n${row}\n`;
  fs.writeFileSync(file, next);
  return true;
}

export const exists = (p) => {
  try {
    fs.lstatSync(p);
    return true;
  } catch {
    return false;
  }
};

export const inside = (p) => p === root || p.startsWith(root + path.sep);
