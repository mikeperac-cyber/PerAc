// The same skills, in the shape other harnesses read.
//
// The assets are plain markdown with a description, so what differs between harnesses is
// the envelope: Cursor wants one `.mdc` rule per skill with its own frontmatter, and
// Codex, Gemini and most others read a single file at the project root. This writes those
// envelopes from the one source, so a skill is edited once.

import fs from "node:fs";
import path from "node:path";
import { root } from "./workspace.mjs";
import { names, pathOf, describe } from "./catalog.mjs";
import * as catalogueIndex from "./index.mjs";
import { load, select } from "./profiles.mjs";

export const TARGETS = {
  cursor: "one .cursor/rules/<name>.mdc per skill, picked up by its description",
  "agents-md": "a single AGENTS.md with every skill inline",
  gemini: "a single GEMINI.md with every skill inline",
};

/** A markdown file without its leading `---` frontmatter block. */
export const withoutFrontmatter = (text) => text.replace(/^---\r?\n[\s\S]*?\r?\n---\r?\n/, "").trim();

/**
 * Skills (and agents) to export: deprecated ones are retired, so they are left out.
 * `profile` narrows to what that profile selects. Each item: { type, name, description, body }.
 */
export function collect({ profile } = {}) {
  const chosen = profile ? load(profile) : null;
  const items = [];
  for (const type of ["skill", "agent"]) {
    const pool = chosen ? select(chosen, type) : names(type);
    for (const name of pool) {
      const assetPath = pathOf(type, name);
      if (catalogueIndex.statusFor(assetPath) === "deprecated") continue;
      const file = path.join(root, type === "skill" ? `skills/${name}/SKILL.md` : `agents/${name}.md`);
      items.push({ type, name, description: describe(type, name), body: withoutFrontmatter(fs.readFileSync(file, "utf8")) });
    }
  }
  return items;
}

const oneLine = (text) => String(text ?? "").replace(/\s+/g, " ").trim();

function cursorRule(item) {
  // `globs:` empty and `alwaysApply: false` make Cursor choose the rule by description.
  // JSON string quoting is valid YAML and protects colons or leading syntax characters.
  return `---\ndescription: ${JSON.stringify(oneLine(item.description))}\nglobs:\nalwaysApply: false\n---\n\n${item.body}\n`;
}

function singleFile(title, items) {
  const parts = [
    `# ${title}`,
    "",
    "Generated from the PerAc workspace — edit the skills there, not this file. Each section says",
    "when to use it; load the matching one instead of improvising the procedure.",
    "",
    ...items.map((item) => `- **${item.name}** (${item.type}) — ${oneLine(item.description)}`),
  ];
  for (const item of items) {
    parts.push("", "---", "", `## ${item.name}`, "", `_${oneLine(item.description)}_`, "", item.body);
  }
  return `${parts.join("\n")}\n`;
}

/** The files a target needs, as [{ file, content }] with paths relative to the output root. */
export function render(target, items) {
  if (target === "cursor") {
    const counts = new Map();
    for (const item of items) counts.set(item.name, (counts.get(item.name) ?? 0) + 1);
    return items.map((item) => {
      const slug = counts.get(item.name) > 1 ? `${item.type}-${item.name}` : item.name;
      return { file: `.cursor/rules/${slug}.mdc`, content: cursorRule(item) };
    });
  }
  if (target === "agents-md") return [{ file: "AGENTS.md", content: singleFile("Agent skills", items) }];
  if (target === "gemini") return [{ file: "GEMINI.md", content: singleFile("Agent skills", items) }];
  throw new Error(`unknown target "${target}" — expected ${Object.keys(TARGETS).join(", ")}`);
}

/** Write the rendered files under `outDir`; returns the paths written. */
export function write(outDir, files) {
  const written = [];
  for (const { file, content } of files) {
    const full = path.join(outDir, file);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    fs.writeFileSync(full, content);
    written.push(full);
  }
  return written;
}
