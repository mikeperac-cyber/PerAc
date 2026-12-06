// Gap mining: which things do you keep asking for that no asset covers?
//
// New skills used to come from intuition. The transcripts already record what was asked,
// so this reads the prompts a person typed (not subagent briefs, not tool results),
// groups the recurring ones, and sets each group against the catalogue. It is a
// heuristic: groups are the first two content words of a prompt, which finds "fix flaky
// test" and "write release notes" but not every idea phrased a different way.

import fs from "node:fs";
import { transcriptFiles } from "./usage.mjs";
import { rank } from "./search.mjs";
import { tokens } from "./text.mjs";

// Claude writes a typed prompt as a string `content`; a tool result is an array, so this
// literal selects only what a person said. Lines written by a delegated agent carry
// `"isSidechain":true` before it, and are somebody else's prompt.
const MARK = Buffer.from('"role":"user","content":"');
const SIDECHAIN = Buffer.from('"isSidechain":true');
const WINDOW = 480;

// Text a harness injects into the user turn is not something the person wrote.
const INJECTED =
  /^(<|\[|\(re-invocation|caveat:|another claude session|this session is being continued|base directory for this skill)/i;

/** The prompt strings typed in one transcript buffer, each trimmed to its opening. */
export function promptsIn(buffer) {
  const found = [];
  let at = buffer.indexOf(MARK);
  while (at !== -1) {
    const start = buffer.lastIndexOf(10, at);
    const sidechain = buffer.subarray(start + 1, at).includes(SIDECHAIN);
    if (!sidechain) {
      const from = at + MARK.length;
      const limit = Math.min(from + WINDOW, buffer.length);
      let end = from;
      // The closing quote is the first one not escaped by a backslash.
      while (end < limit) {
        if (buffer[end] === 92) end += 2;
        else if (buffer[end] === 34) break;
        else end += 1;
      }
      const raw = buffer.subarray(from, Math.min(end, limit)).toString("utf8");
      let text;
      try {
        text = JSON.parse(`"${raw}"`);
      } catch {
        // A window that ended inside an escape: the opening is all that is needed anyway.
        text = raw.replace(/\\[nrt"\\]/g, " ").replace(/\\$/, "");
      }
      text = text.replace(/\s+/g, " ").trim();
      if (text.length >= 12 && !INJECTED.test(text)) found.push(text);
    }
    at = buffer.indexOf(MARK, at + 1);
  }
  return found;
}

/** A prompt's group: its first two content words, or null when it has fewer. */
export function keyOf(prompt) {
  const words = tokens(prompt).slice(0, 2);
  return words.length === 2 ? words.join(" ") : null;
}

/** Group prompts and rank the groups: [{ key, count, example }], most frequent first. */
export function cluster(prompts, { minCount = 3 } = {}) {
  const groups = new Map();
  for (const prompt of prompts) {
    const key = keyOf(prompt);
    if (!key) continue;
    const group = groups.get(key) ?? { key, count: 0, example: prompt.slice(0, 90) };
    group.count += 1;
    groups.set(key, group);
  }
  return [...groups.values()].filter((group) => group.count >= minCount).sort((a, b) => b.count - a.count || a.key.localeCompare(b.key));
}

/**
 * Set each group against the catalogue: `coveredBy` is the best asset when its score
 * reaches `covered`, otherwise null — that group is a candidate skill.
 */
export function annotate(groups, rows, { covered = 0.5 } = {}) {
  return groups.map((group) => {
    const best = rank(group.key, rows, { limit: 1 })[0];
    return { ...group, coveredBy: best && best.score >= covered ? best.path : null, closest: best?.path ?? null };
  });
}

/** Read every transcript and return the prompts typed in them. */
export function collect({ source = "claude", roots = null } = {}) {
  const prompts = [];
  let files = 0;
  for (const file of transcriptFiles({ source, roots })) {
    files += 1;
    prompts.push(...promptsIn(fs.readFileSync(file)));
  }
  return { files, prompts };
}
