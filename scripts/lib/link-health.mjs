// How healthy each harness's links into this repo are, as data.
//
// doctor prints the detail (one line per asset, plus repairs); the report wants the same
// answer as counts. Both classify through `link-state.mjs` and read the Harnesses column
// through `index.mjs`, so the page cannot tell a different story than the command.
//
// This reads the home directory, so the report only calls it when asked to.

import fs from "node:fs";
import path from "node:path";
import { root, inside } from "./workspace.mjs";
import { names as assetNames } from "./catalog.mjs";
import { linkState } from "./link-state.mjs";
import { baseFor, resolveAsset, names as harnessNames } from "./harness-target.mjs";
import * as catalogueIndex from "./index.mjs";

const ZERO = {
  linked: 0,
  missing: 0,
  dangling: 0,
  foreign: 0,
  copy: 0,
  orphan: 0,
  drifted: 0,
  expected: 0,
};

// Entries inside a harness skills/ or agents/ dir that link into this repo even though
// no expected asset for this target claims them (e.g. a deleted or unsupported asset).
function countOrphans(base, expectedDests) {
  let orphans = 0;
  for (const sub of ["skills", "agents"]) {
    const dir = path.join(base, sub);
    if (!fs.existsSync(dir)) continue;
    for (const entry of fs.readdirSync(dir)) {
      if (entry.startsWith(".") || entry === "README.md") continue;
      const full = path.join(dir, entry);
      if (expectedDests.has(full)) continue;
      try {
        if (!fs.lstatSync(full).isSymbolicLink()) continue;
        const target = path.resolve(dir, fs.readlinkSync(full));
        if (inside(target)) orphans += 1;
      } catch {
        continue;
      }
    }
  }
  return orphans;
}

/**
 * health({ targets = names, bases = {} } = {}) →
 * [{ target, present, linked, missing, dangling, foreign, copy, orphan, drifted, expected }]
 *
 * `bases` overrides a harness root per target, the way `--dest` does, so a test can point
 * at a fixture instead of the machine's home directory. The base itself is not returned:
 * the report only needs the counts, and a snapshot must not carry a machine path.
 */
export function health({ targets = harnessNames, bases = {} } = {}) {
  return targets.map((targetName) => {
    const base = baseFor(targetName, bases[targetName]);
    const counts = { ...ZERO };
    const expectedDests = new Set();
    for (const type of ["skill", "agent"]) {
      for (const name of assetNames(type)) {
        const assetPath = type === "skill" ? `skills/${name}` : `agents/${name}.md`;
        // An asset for another harness is not missing here, the same rule doctor uses.
        if (!catalogueIndex.supports(targetName, assetPath)) continue;
        counts.expected += 1;
        const resolved = resolveAsset(targetName, type, name, bases[targetName]);
        expectedDests.add(resolved.dest);
        const state = linkState(resolved.dest, path.join(root, assetPath));
        if (state.state === "copy") {
          counts.copy += 1;
          if (state.drifted) counts.drifted += 1;
        } else if (Object.hasOwn(counts, state.state)) {
          counts[state.state] += 1;
        }
      }
    }
    const present = fs.existsSync(base);
    if (present) counts.orphan += countOrphans(base, expectedDests);
    return { target: targetName, present, ...counts };
  });
}
