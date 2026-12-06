// A working folder for one run of the skill pipeline.
//
// The chain is described in prose and checked as data, but a run of it had nowhere to
// live: each step's output was whatever the chat happened to contain. This scaffolds one
// markdown file per step, in chain order, each naming the file it reads from, so the
// hand-off between steps is a file and `status` can say where a run has got to.

import fs from "node:fs";
import path from "node:path";
import { graph } from "./pipeline.mjs";

export const STATES = ["todo", "doing", "done"];
export const SLUG = /^[a-z0-9][a-z0-9-]*$/;

/** The chain's skills in order, from its head to its end (skill names, not paths). */
export function order() {
  const { steps } = graph();
  const next = new Map(steps.map((step) => [step.skill, step.next]));
  const referenced = new Set([...next.values()].filter(Boolean));
  const head = steps.map((step) => step.skill).find((skill) => !referenced.has(skill));
  const chain = [];
  const seen = new Set();
  for (let current = head; current && !seen.has(current); current = next.get(current)) {
    seen.add(current);
    chain.push(current.replace(/^skills\//, ""));
  }
  return chain;
}

const fileFor = (index, skill) => `${String(index).padStart(2, "0")}-${skill}.md`;

/** Create `<dir>/<slug>/` with a brief and one file per step. Returns the files written. */
export function scaffold(dir, slug, chain = order()) {
  const base = path.join(dir, slug);
  if (fs.existsSync(base)) throw new Error(`${base} already exists — pick another name or delete it`);
  fs.mkdirSync(base, { recursive: true });
  const written = [];
  const put = (file, text) => {
    fs.writeFileSync(path.join(base, file), text);
    written.push(file);
  };
  put("00-brief.md", `# Brief — ${slug}\n\nWhat is being asked, in your own words. The first step reads this.\n`);
  let previous = "00-brief.md";
  chain.forEach((skill, index) => {
    const file = fileFor(index + 1, skill);
    put(
      file,
      [
        `# ${index + 1}. ${skill}`,
        "",
        `- skill: skills/${skill}`,
        `- input: ${previous}`,
        `- status: todo   (todo | doing | done)`,
        "",
        `Run the skill on the input file, write what it produced under Output, then set the status.`,
        "",
        "## Output",
        "",
      ].join("\n"),
    );
    previous = file;
  });
  return written;
}

const words = (text) => (text.match(/\S+/g) ?? []).length;

/** Where a run has got to: [{ file, skill, state, words, problem }] in chain order. */
export function status(dir, slug) {
  const base = path.join(dir, slug);
  if (!fs.existsSync(base)) throw new Error(`no flow "${slug}" under ${dir}`);
  return fs
    .readdirSync(base)
    .filter((file) => /^\d\d-.+\.md$/.test(file) && file !== "00-brief.md")
    .sort()
    .map((file) => {
      const text = fs.readFileSync(path.join(base, file), "utf8");
      const declared = /^- status:\s*(todo|doing|done)\b/m.exec(text)?.[1] ?? "todo";
      const output = words(text.split(/^## Output\s*$/m)[1] ?? "");
      const skill = /^- skill:\s*skills\/(\S+)/m.exec(text)?.[1] ?? file.replace(/^\d\d-|\.md$/g, "");
      let problem = null;
      if (declared === "done" && output === 0) problem = "marked done with nothing under Output";
      if (declared === "todo" && output > 0) problem = "has output but is still marked todo";
      // A step is finished when it says so *and* has something to show: a bare "done" is a
      // claim, and the next step would be reading an empty file.
      return { file, skill, state: declared, words: output, complete: declared === "done" && output > 0, problem };
    });
}

/** The first step that is not genuinely finished, or null when the run is. */
export const next = (steps) => steps.find((step) => !step.complete) ?? null;

/** Slugs of the flows under `dir`. */
export function flows(dir) {
  if (!fs.existsSync(dir)) return [];
  return fs
    .readdirSync(dir, { withFileTypes: true })
    .filter((entry) => entry.isDirectory() && fs.existsSync(path.join(dir, entry.name, "00-brief.md")))
    .map((entry) => entry.name)
    .sort();
}
