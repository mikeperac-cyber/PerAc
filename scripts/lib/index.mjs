// INDEX.md as data, not as a string to search.
//
// Coverage used to be `index.includes(assetPath)`, which passes for `skills/search`
// when only `skills/search-plus` is listed. Parsing rows makes the check exact, and
// gives the rest of the workspace (new, librarian, a future list command) something
// to read instead of a Markdown table to grep.

import fs from "node:fs";
import path from "node:path";
import { root } from "./workspace.mjs";

export const INDEX_FILE = path.join(root, "INDEX.md");
const FALLBACK = ["| Type | Name | Path | What it's for | Harnesses |", "| --- | --- | --- | --- | --- |"];

/** Split a table row on unescaped pipes; `\|` inside a description stays one cell. */
function cellsOf(line) {
  const body = line.trim().replace(/^\|/, "").replace(/\|$/, "");
  return body.split(/(?<!\\)\|/).map((cell) => cell.trim().replace(/\\\|/g, "|"));
}

/** Parse table rows; ignores the header, the separator and anything that is not a row. */
export function parse(text) {
  const rows = [];
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim().startsWith("|")) continue;
    const cells = cellsOf(line);
    if (cells.length < 3) continue;
    if (/^:?-{3,}:?$/.test(cells[0])) continue;
    if (cells[0] === "Type") continue;
    rows.push({
      type: cells[0],
      name: cells[1],
      path: cells[2],
      description: cells[3] ?? "",
      harnesses: cells[4] ?? "",
    });
  }
  return rows;
}

function read(file) {
  return fs.existsSync(file) ? fs.readFileSync(file, "utf8") : "";
}

export function rows(file = INDEX_FILE) {
  return parse(read(file));
}

/** Exact path membership. `skills/search` is not covered by `skills/search-plus`. */
export function hasPath(assetPath, file = INDEX_FILE) {
  return rows(file).some((row) => row.path === assetPath);
}

/** Assets ({path} or plain paths) that the catalogue does not list yet. */
export function missing(assets, file = INDEX_FILE) {
  const known = new Set(rows(file).map((row) => row.path));
  return assets
    .map((asset) => (typeof asset === "string" ? asset : asset.path))
    .filter((assetPath) => assetPath && !known.has(assetPath));
}

/** Append one row, skipping a path that is already catalogued. Returns rows written. */
export function appendRow({ type, name, path: assetPath, description, harnesses = "claude" }, file = INDEX_FILE) {
  if (hasPath(assetPath, file)) return 0;
  const clean = String(description ?? "TODO: one sentence on what this is and when to use it.")
    .replace(/\r?\n/g, " ")
    .replace(/\|/g, "\\|");
  const row = `| ${type} | ${name} | ${assetPath} | ${clean} | ${harnesses} |`;
  const current = read(file) || `${FALLBACK.join("\n")}\n`;
  const next = current.endsWith("\n") ? `${current}${row}\n` : `${current}\n${row}\n`;
  fs.writeFileSync(file, next);
  return 1;
}
