#!/usr/bin/env node
// The skill pipeline as a diagram, from the same graph() that check.mjs and the page read.
//
//   node scripts/graph.mjs              # text: the chain, the side feeds, the counts
//   node scripts/graph.mjs --mermaid    # paste into a document
//   node scripts/graph.mjs --dot        # graphviz
//   node scripts/graph.mjs --json       # the graph itself, for another tool
import { graph } from "./lib/pipeline.mjs";
import { parseOrExit } from "./lib/cli.mjs";

const SPEC = {
  name: "scripts/graph.mjs",
  summary: "Draw the skill pipeline from the 'Next in the pipeline' lines: text, Mermaid, DOT or JSON.",
  flags: ["mermaid", "dot", "json"],
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const chosen = ["mermaid", "dot", "json"].filter((format) => args.flags[format]);
if (chosen.length > 1) {
  console.error(`error: choose one format — ${chosen.map((format) => `--${format}`).join(" and ")}`);
  process.exit(2);
}

const data = graph();
const name = (assetPath) => String(assetPath ?? "").replace(/^skills\//, "");
// Mermaid and DOT identifiers cannot carry a slash; the label keeps the real name.
const id = (assetPath) => name(assetPath).replace(/[^a-zA-Z0-9]/g, "_");

function text() {
  if (data.steps.length === 0) {
    console.log("the pipeline is empty — no skill names a next step");
    return;
  }
  console.log(data.steps.map((step) => name(step.skill)).join(" → "));

  // The walk is the longest chain; anything else with an edge is a side feed
  // (ui-design → implementation-plan), and leaving those out misdraws the graph.
  const walked = new Set(data.steps.map((step) => `${step.skill}>${step.next}`));
  const side = data.edges.filter((edge) => !walked.has(`${edge.from}>${edge.to}`));
  if (side.length) {
    console.log(`\nside feeds: ${side.map((edge) => `${name(edge.from)} → ${name(edge.to)}`).join(", ")}`);
  }
  console.log(`\n${data.steps.length} step(s), ${data.edges.length} edge(s), ends at ${name(data.end)}`);
}

function mermaid() {
  const lines = ["flowchart LR"];
  for (const edge of data.edges) {
    lines.push(`  ${id(edge.from)}["${name(edge.from)}"] --> ${id(edge.to)}["${name(edge.to)}"]`);
  }
  if (data.stranded.length) {
    lines.push("  classDef stranded fill:#fee,stroke:#c00");
    for (const assetPath of data.stranded) lines.push(`  ${id(assetPath)}["${name(assetPath)}"]:::stranded`);
  }
  console.log(lines.join("\n"));
}

function dot() {
  const lines = ["digraph pipeline {", "  rankdir=LR;"];
  for (const edge of data.edges) lines.push(`  "${name(edge.from)}" -> "${name(edge.to)}";`);
  for (const assetPath of data.stranded) lines.push(`  "${name(assetPath)}" [style=dashed];`);
  lines.push("}");
  console.log(lines.join("\n"));
}

const format = chosen[0] ?? "text";
if (format === "json") {
  console.log(
    JSON.stringify(
      {
        steps: data.steps.map((step) => ({ skill: name(step.skill), next: step.next ? name(step.next) : null })),
        edges: data.edges.map((edge) => ({ from: name(edge.from), to: name(edge.to) })),
        end: data.end ? name(data.end) : null,
        stranded: data.stranded.map(name),
        problems: data.problems,
      },
      null,
      2,
    ),
  );
} else if (format === "mermaid") mermaid();
else if (format === "dot") dot();
else text();

// The same verdict as the `pipeline` rule: a broken chain is a failed command, so a
// script can gate on `node bin/perac graph --json`.
if (data.problems.length) {
  for (const problem of data.problems) console.error(`! ${problem}`);
  process.exitCode = 1;
}
