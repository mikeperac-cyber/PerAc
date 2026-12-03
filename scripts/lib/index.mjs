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
const FALLBACK = [
  "| Type | Name | Path | What it's for | Harnesses | Status |",
  "| --- | --- | --- | --- | --- | --- |",
];

// An asset that earns its context is active; one being tried is trial; one on the way
// out is deprecated. Without a state, retiring meant deleting, and the 111 assets no
// transcript mentions had only "delete" as an answer.
export const STATUSES = ["active", "trial", "deprecated"];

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
      // A row written before the column existed is active, not unclassifiable.
      status: cells[5] ?? "active",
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

/**
 * Harness names a row claims, or null when it claims none (any harness).
 *
 * The Harnesses column was decorative: `INDEX.md` said a skill was `claude`-only while
 * `link.mjs --target codex` linked it anyway. Reading the cell here is what lets linking
 * and doctor honour it, and check.mjs reject a name that is not a harness at all.
 */
export function harnessesFor(assetPath, file = INDEX_FILE) {
  const row = rows(file).find((entry) => entry.path === assetPath);
  if (!row) return null;
  const cell = row.harnesses.trim();
  if (!cell || cell === "—" || cell === "-") return null;
  return cell
    .split(",")
    .map((name) => name.trim().toLowerCase())
    .filter(Boolean);
}

/** The Status cell for this asset, or null when the catalogue has no such row. */
export function statusFor(assetPath, file = INDEX_FILE) {
  const row = rows(file).find((entry) => entry.path === assetPath);
  return row ? row.status : null;
}

/** Whether one harness should link or check this asset (uncatalogued means anywhere). */
export function supports(targetName, assetPath, file = INDEX_FILE) {
  const claimed = harnessesFor(assetPath, file);
  return claimed === null || claimed.includes(targetName);
}

/** Append one row, skipping a path that is already catalogued. Returns rows written. */
export function appendRow(
  { type, name, path: assetPath, description, harnesses = "claude", status = "active" },
  file = INDEX_FILE,
) {
  if (hasPath(assetPath, file)) return 0;
  const clean = String(description ?? "TODO: one sentence on what this is and when to use it.")
    .replace(/\r?\n/g, " ")
    .replace(/\|/g, "\\|");
  const row = `| ${type} | ${name} | ${assetPath} | ${clean} | ${harnesses} | ${status} |`;
  const current = read(file) || `${FALLBACK.join("\n")}\n`;
  const next = current.endsWith("\n") ? `${current}${row}\n` : `${current}\n${row}\n`;
  fs.writeFileSync(file, next);
  return 1;
}
