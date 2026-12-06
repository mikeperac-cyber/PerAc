// What changed in an asset, from git.
//
// Skills and agents are versioned by git alone (docs/conventions.md), so "what changed
// since the copy a harness last loaded" is a `git log` over the asset's path. This wraps
// that so every other command gets commits as data, with a clear answer when there is no
// repository to ask.

import { spawnSync } from "node:child_process";
import { root } from "./workspace.mjs";
import { names, pathOf, exists } from "./catalog.mjs";

const FIELD = "\u001f";

function git(argv) {
  const result = spawnSync("git", argv, { cwd: root, encoding: "utf8", maxBuffer: 16 * 1024 * 1024 });
  return { ok: result.status === 0 && !result.error, out: result.stdout ?? "", err: (result.stderr ?? "").trim() || result.error?.message || "" };
}

/** Whether `ref` names a commit here (so a typo is an error, not an empty log). */
export const refExists = (ref) => git(["rev-parse", "--verify", "--quiet", `${ref}^{commit}`]).ok;

/** Parse the `hash<US>date<US>subject` lines `commits` asks git for. */
export function parseLog(text) {
  return String(text)
    .split(/\r?\n/)
    .filter((line) => line.trim())
    .map((line) => {
      const [hash, date, subject] = line.split(FIELD);
      return { hash, date, subject };
    });
}

/** Commits touching one repo-relative path, newest first. `since` is a ref, exclusive. */
export function commits(assetPath, { since = null, limit = 10 } = {}) {
  const argv = ["log", `--format=%h${FIELD}%as${FIELD}%s`, "-n", String(limit)];
  argv.push(since ? `${since}..HEAD` : "HEAD", "--", assetPath);
  const result = git(argv);
  if (!result.ok) throw new Error(result.err || "git log failed");
  return parseLog(result.out);
}

/** A name or a path to the asset path it means: `code-review` → `skills/code-review`. */
export function resolveAsset(input) {
  const clean = String(input).replace(/\\/g, "/").replace(/\/$/, "").replace(/\.md$/, "");
  const fromPath = /^(skills|agents)\/([a-z0-9][a-z0-9-]*)/.exec(clean);
  if (fromPath) {
    const type = fromPath[1] === "skills" ? "skill" : "agent";
    return exists(type, fromPath[2]) ? pathOf(type, fromPath[2]) : null;
  }
  for (const type of ["skill", "agent"]) if (exists(type, clean)) return pathOf(type, clean);
  return null;
}

/** Every skill and agent path, the default scope. */
export const allAssets = () => [...names("skill").map((n) => pathOf("skill", n)), ...names("agent").map((n) => pathOf("agent", n))];
