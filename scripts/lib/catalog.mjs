// One answer to "what is an asset, and does this one exist?".
//
// `link` resolved names with pick(), `check` with assetExists(), `evals` with two type
// strings compared by hand — three behaviours for one question. Every script now goes
// through here, so a name that links is the same name that validates.

import fs from "node:fs";
import path from "node:path";
import { root, list, descriptionOf } from "./workspace.mjs";

export const TYPES = {
  skill: {
    label: "skill",
    dir: "skills",
    kind: "dir",
    entry: (name) => `skills/${name}/SKILL.md`,
  },
  agent: {
    label: "agent",
    dir: "agents",
    kind: "file",
    entry: (name) => `agents/${name}.md`,
  },
  mcp: {
    label: "MCP server",
    dir: "mcp",
    kind: "dir",
    entry: (name) => `mcp/${name}/package.json`,
  },
  plugin: {
    label: "plugin",
    dir: "plugins",
    kind: "dir",
    entry: (name) => `plugins/${name}/plugin.json`,
  },
};

export const types = Object.keys(TYPES);

/** Repo-relative path of the asset itself (what INDEX.md lists). */
export function pathOf(type, name) {
  const definition = TYPES[type];
  if (!definition) return null;
  return definition.kind === "file" ? `${definition.dir}/${name}.md` : `${definition.dir}/${name}`;
}

/** Names of every asset of one type, sorted by the directory listing. */
export function names(type) {
  const definition = TYPES[type];
  if (!definition) return [];
  const entries = list(definition.dir, definition.kind);
  return definition.kind === "file"
    ? entries.filter((entry) => entry.endsWith(".md")).map((entry) => entry.replace(/\.md$/, ""))
    : entries;
}

/** An asset exists when its entry file exists, not merely when its folder does. */
export function exists(type, name) {
  const definition = TYPES[type];
  if (!definition || !name) return false;
  return fs.existsSync(path.join(root, definition.entry(name)));
}

/** The description INDEX.md and the harness show for this asset. */
export function describe(type, name) {
  return descriptionOf(type, name) ?? "";
}

export function resolve(type, name) {
  if (!exists(type, name)) return null;
  return { type, name, path: pathOf(type, name), description: describe(type, name) };
}

/** Every asset in the workspace, flattened: { type, name, path, description }. */
export function assets() {
  return types.flatMap((type) =>
    names(type).map((name) => ({
      type,
      name,
      path: pathOf(type, name),
      description: describe(type, name),
    })),
  );
}
