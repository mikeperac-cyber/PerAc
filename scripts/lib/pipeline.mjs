// The skill pipeline as a graph: who follows whom, where it ends, what breaks it.
//
// check.mjs read this chain inside one rule, so anything else that wanted to draw the
// pipeline — bin/perac report — would have had to read the same "Next in the pipeline"
// path again and could disagree with the check. One reader, two surfaces, and the rule's
// sentences are returned unchanged.

import fs from "node:fs";
import path from "node:path";
import { root } from "./workspace.mjs";
import { exists as assetExists, names } from "./catalog.mjs";

const NEXT = /Next in the pipeline:\s*`(skills\/[a-z0-9-]+)`/g;

/**
 * { steps: [{ skill, next }], end, stranded, problems }
 *
 * `steps` is the chain in order, each with its successor (`next` is null for the one
 * end), `end` is that skill or null, `stranded` are members that never reach it, and
 * `problems` are the same sentences the `pipeline` rule reports.
 */
export function graph() {
  const problems = [];
  const successors = new Map();
  const referenced = new Set();

  for (const name of names("skill")) {
    const assetPath = `skills/${name}`;
    const text = fs.readFileSync(path.join(root, assetPath, "SKILL.md"), "utf8");
    // A path that does not exist is crossReferences' finding; following it here would
    // report the same typo twice, once as a step and once as a missing asset.
    const next = [...text.matchAll(NEXT)]
      .map((match) => match[1])
      .filter((target) => assetExists("skill", target.slice("skills/".length)));
    if (next.length > 1) {
      problems.push(`${assetPath}: names ${next.length} next steps — one successor per skill`);
    }
    successors.set(assetPath, next[0] ?? null);
    if (next[0]) referenced.add(next[0]);
  }

  // A skill is in the pipeline when it names a next step or is named as one.
  const members = [...successors.keys()].filter((assetPath) => successors.get(assetPath) || referenced.has(assetPath));
  if (members.length === 0) return { steps: [], end: null, stranded: [], problems };

  const ends = members.filter((assetPath) => !successors.get(assetPath));
  if (ends.length === 0) {
    problems.push("skills/: the pipeline never ends — every skill names a next step, so none finishes it");
    return { steps: [], end: null, stranded: [], problems };
  }
  if (ends.length > 1) {
    problems.push(`skills/: ${ends.length} skills name no next step (${ends.join(", ")}) — exactly one end expected`);
    return { steps: [], end: null, stranded: [], problems };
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
    problems.push(`skills/: never reaches ${ends[0]} — ${stranded.join(", ")} (a cycle or a missing step)`);
  }

  // The chain in order, from the step nobody names: the page draws it as a flow, and a
  // cycle stops the walk rather than looping. More than one skill can start a chain
  // (several entries feed the same end), so the page draws the longest walk — the
  // head that completes the most of the pipeline.
  const walk = (head) => {
    const chain = [];
    for (let current = head; current && !chain.some((step) => step.skill === current); current = successors.get(current) ?? null) {
      chain.push({ skill: current, next: successors.get(current) ?? null });
    }
    return chain;
  };
  const steps = members
    .filter((member) => !referenced.has(member))
    .map(walk)
    .reduce((longest, chain) => (chain.length > longest.length ? chain : longest), []);

  return { steps, end: ends[0], stranded, problems };
}
