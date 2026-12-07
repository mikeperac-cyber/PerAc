// The skill pipeline as a graph: who follows whom, where it ends, what breaks it.
//
// check.mjs read this chain inside one rule, so anything else that wanted to draw the
// pipeline — bin/perac report — would have had to read the same "Next in the pipeline"
// path again and could disagree with the check. One reader, two surfaces, and the rule's
// sentences are returned unchanged.

import fs from "node:fs";
import path from "node:path";
import { root, frontmatter } from "./workspace.mjs";
import { exists as assetExists, names } from "./catalog.mjs";

const NEXT = /Next in the pipeline:\s*`(skills\/[a-z0-9-]+)`/g;

/**
 * A skill is in the chain, or it writes down why it is not: `pipeline: none`.
 *
 * Membership used to be inferred — name a next step, or be named by one — so a skill
 * that did neither was not a member and the checker said nothing about it. The silence
 * is now a finding; the waiver is how it becomes a decision.
 */
export function unexplained(next, referenced, waives) {
  return !next && !referenced && !waives;
}

/**
 * { steps: [{ skill, next }], edges: [{ from, to }], end, stranded, problems }
 *
 * `steps` is the longest chain in order, each with its successor (`next` is null for the
 * one end); `edges` is every member's successor, so a diagram can show the side feeds
 * that `steps` leaves out. `end` is that skill or null, `stranded` are members that never
 * reach it, and `problems` are the same sentences the `pipeline` rule reports.
 */
export function graph() {
  const problems = [];
  const successors = new Map();
  const referenced = new Set();

  const entries = names("skill").flatMap((name) => {
    const assetPath = `skills/${name}`;
    const file = path.join(root, assetPath, "SKILL.md");
    if (!fs.existsSync(file)) return [];
    // A path that does not exist is crossReferences' finding; following it here would
    // report the same typo twice, once as a step and once as a missing asset.
    const next = [...fs.readFileSync(file, "utf8").matchAll(NEXT)]
      .map((match) => match[1])
      .filter((target) => assetExists("skill", target.slice("skills/".length)));
    if (next.length > 1) {
      problems.push(`${assetPath}: names ${next.length} next steps — one successor per skill`);
    }
    const waiver = String(frontmatter(file)?.pipeline ?? "").trim().toLowerCase() === "none";
    return [{ assetPath, next: next[0] ?? null, waiver }];
  });

  for (const entry of entries) {
    successors.set(entry.assetPath, entry.next);
    if (entry.next) referenced.add(entry.next);
  }

  // Decided after the whole list is read: a skill named by a later one is a member, so
  // the check must not judge a file before its referrer has been seen.
  for (const { assetPath, next, waiver } of entries) {
    if (unexplained(next, referenced.has(assetPath), waiver)) {
      problems.push(
        `${assetPath}: not in the pipeline — name a next step, or add "pipeline: none" to its frontmatter if it is deliberately outside`,
      );
    }
  }

  // A skill is in the pipeline when it names a next step or is named as one.
  const members = [...successors.keys()].filter((assetPath) => successors.get(assetPath) || referenced.has(assetPath));
  if (members.length === 0) return { steps: [], edges: [], end: null, stranded: [], problems };

  const ends = members.filter((assetPath) => !successors.get(assetPath));
  if (ends.length === 0) {
    problems.push("skills/: the pipeline never ends — every skill names a next step, so none finishes it");
    return { steps: [], edges: [], end: null, stranded: [], problems };
  }
  if (ends.length > 1) {
    problems.push(`skills/: ${ends.length} skills name no next step (${ends.join(", ")}) — exactly one end expected`);
    return { steps: [], edges: [], end: null, stranded: [], problems };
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

  // Every edge, so a diagram shows `ui-design -> implementation-plan` as well as the
  // longest walk that `steps` records.
  const edges = members
    .map((member) => ({ from: member, to: successors.get(member) ?? null }))
    .filter((edge) => edge.to);

  return { steps, edges, end: ends[0], stranded, problems };
}
