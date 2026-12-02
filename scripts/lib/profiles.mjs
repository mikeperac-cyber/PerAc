// Profiles: one named subset of the workspace, resolved through the catalogue.
//
// `link` selected with pick(), `check` re-implemented the same membership test with its
// own assetExists(). Now both call this module, so a profile can never link one set of
// assets and validate a different one.

import fs from "node:fs";
import path from "node:path";
import { root, readJson } from "./workspace.mjs";
import { exists, names } from "./catalog.mjs";

export class ProfileError extends Error {}

const DIR = path.join(root, "profiles");

// Profile keys are plural for skills/agents and singular for MCP servers.
export const KEYS = { skill: "skills", agent: "agents", mcp: "mcp" };

export function available(dir = DIR) {
  if (!fs.existsSync(dir)) return [];
  return fs
    .readdirSync(dir)
    .filter((file) => file.endsWith(".json"))
    .map((file) => file.replace(/\.json$/, ""))
    .sort();
}

export function load(name, dir = DIR) {
  const file = path.join(dir, `${name}.json`);
  if (!fs.existsSync(file)) {
    const all = available(dir);
    throw new ProfileError(`no profile "${name}"${all.length ? ` — available: ${all.join(", ")}` : ""}`);
  }
  const profile = readJson(file);
  if (!profile) throw new ProfileError(`profiles/${name}.json is not valid JSON`);
  return profile;
}

/** The asset names a profile selects for one type. "*" means everything, [] means none. */
export function select(profile, type) {
  const key = KEYS[type];
  if (!key) return [];
  const wanted = profile?.[key] ?? [];
  if (!Array.isArray(wanted)) return [];
  const all = names(type);
  return wanted.includes("*") ? all : all.filter((name) => wanted.includes(name));
}

/** References that do not resolve — the checker reports these, linking refuses on them. */
export function unknown(profile) {
  const problems = [];
  for (const [type, key] of Object.entries(KEYS)) {
    const listed = profile?.[key];
    if (listed === undefined) continue;
    if (!Array.isArray(listed)) {
      problems.push(`${key} must be an array`);
      continue;
    }
    for (const name of listed) {
      if (name === "*") continue;
      if (!exists(type, name)) problems.push(`${key} entry "${name}" does not exist`);
    }
  }
  return problems;
}
