// Where each harness keeps its things — the one map link, doctor and harness read.
//
// Two harnesses exist, so this is a real seam rather than a hypothetical one, yet the
// layout used to be copied into three scripts. docs/harness-setup.md already described
// this module ("add an entry to the targets list"); now the entry it describes exists.

import os from "node:os";
import path from "node:path";

export class TargetError extends Error {}

/**
 * Claude keeps registered MCP servers beside its config directory, in ~/.claude.json —
 * not inside ~/.claude, which is why this takes the base and looks at its parent.
 */
function claudeMcps(base) {
  return path.join(path.dirname(base), ".claude.json");
}

/** The layout every file-based harness uses: skills/<name> and agents/<name>.md. */
export function standardAsset(base, type, name) {
  if (type === "skill") return path.join(base, "skills", name);
  if (type === "agent") return path.join(base, "agents", `${name}.md`);
  return null;
}

export const TARGETS = {
  claude: {
    name: "claude",
    root: () => path.join(os.homedir(), ".claude"),
    // Where one asset of a linkable type goes under a harness root.
    asset: standardAsset,
    // Where registered MCP servers live, or null when the harness is not JSON.
    mcps: claudeMcps,
    settings: (base) => path.join(base, "settings.json"),
    instructions: null,
    sample: {
      settings: "harness/claude/settings.json",
      hooks: "harness/claude/hooks.example.json",
    },
  },
  codex: {
    name: "codex",
    root: () => path.join(os.homedir(), ".codex"),
    asset: standardAsset,
    // Codex keeps MCP servers in config.toml, which this repo does not rewrite.
    mcps: null,
    settings: null,
    // Project instructions live in the project being worked on, not in ~/.codex.
    instructions: () => path.resolve("AGENTS.md"),
    sample: {
      instructions: "harness/codex/AGENTS.md",
    },
  },
};

export const names = Object.keys(TARGETS);

function target(name) {
  const found = TARGETS[name];
  if (!found) throw new TargetError(`unknown harness "${name}" — expected ${names.join(" or ")}`);
  return found;
}

export { target };

/**
 * Where one asset lands. `baseOverride` is the --dest flag: a harness root for this run.
 * asset() returns null for types a harness has no place for (an MCP server is registered
 * through a config file, not linked), and that becomes an error rather than a bad path.
 */
export function resolveAsset(targetName, type, assetName, baseOverride) {
  const harness = target(targetName);
  const base = baseOverride ? path.resolve(baseOverride) : harness.root();
  const dest = harness.asset(base, type, assetName);
  if (!dest) throw new TargetError(`${targetName} has no place for ${type} assets`);
  return { target: harness.name, base, dest, dir: type === "skill" };
}

/**
 * The file where this harness keeps registered MCP servers. --dest names that file
 * directly, since a JSON config is not a directory. Codex has none: it is TOML.
 */
export function mcpConfig(targetName, fileOverride) {
  const harness = target(targetName);
  if (fileOverride) return path.resolve(fileOverride);
  if (!harness.mcps) {
    throw new TargetError(`${targetName} registers MCP servers in config.toml — add the printed [mcp_servers.<name>] block by hand`);
  }
  return harness.mcps(harness.root());
}

/** The harness root for this run, honouring --dest. */
export function baseFor(targetName, baseOverride) {
  return baseOverride ? path.resolve(baseOverride) : target(targetName).root();
}
