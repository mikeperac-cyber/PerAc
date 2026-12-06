// The workspace as one document: a pure function from a snapshot to HTML.
//
// Nothing here reads a file: `snapshot()` gathers, `render()` draws, so the page can be
// written by `report` and served by `serve` from the same function with no drift.
//
// The server renders every row; the inline script only toggles `hidden` on those rows and
// updates a count. It never builds markup and never fetches, so the page works from disk
// with JavaScript off, just without the filters.

export function escapeHtml(value) {
  return String(value)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

const LAYOUTS = new Set(["signal", "editorial"]);

const STYLES = `
:root {
  color-scheme: dark;
  --bg: #0b0e14;
  --surface: #121722;
  --surface-2: #171e2b;
  --text: #e6edf7;
  --muted: #8a97ab;
  --border: #222b3b;
  --accent: #f0b429;
  --problem: #f47067;
  --warning: #d9a24a;
  --note: #6cb6ff;
  --ok: #6fd08c;
  --radius: 14px;
  --shadow: 0 1px 0 rgba(255, 255, 255, 0.03), 0 12px 32px -18px rgba(0, 0, 0, 0.9);
}
* { box-sizing: border-box; }
html { background: var(--bg); }
body {
  margin: 0 auto;
  max-width: 1160px;
  padding: 40px 24px 80px;
  color: var(--text);
  font: 15px/1.55 "ui-sans-serif", "Segoe UI", system-ui, -apple-system, sans-serif;
  -webkit-font-smoothing: antialiased;
}
a { color: var(--accent); }
h1, h2, h3 { margin: 0; letter-spacing: -0.01em; }
.masthead { display: flex; flex-wrap: wrap; align-items: flex-end; gap: 16px 32px; justify-content: space-between; }
.eyebrow { margin: 0 0 6px; color: var(--muted); font-size: 12px; letter-spacing: 0.16em; text-transform: uppercase; }
.masthead h1 { font-size: clamp(28px, 4vw, 40px); font-weight: 650; }
.masthead .meta { margin: 0; color: var(--muted); font-size: 13px; }
.stats { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 12px; margin: 28px 0 36px; }
.stat { background: var(--surface); border: 1px solid var(--border); border-radius: var(--radius); padding: 18px 20px; box-shadow: var(--shadow); }
.stat .value { display: block; font-size: 30px; font-weight: 650; line-height: 1.1; font-variant-numeric: tabular-nums; }
.stat .label { display: block; margin-top: 4px; color: var(--muted); font-size: 12px; letter-spacing: 0.08em; text-transform: uppercase; }
.stat.is-problem .value { color: var(--problem); }
.panels { display: grid; grid-template-columns: minmax(0, 1.1fr) minmax(0, 0.9fr); gap: 20px; align-items: start; }
section.card { background: var(--surface); border: 1px solid var(--border); border-radius: var(--radius); padding: 22px 24px; box-shadow: var(--shadow); }
section.card + section.card { margin-top: 20px; }
.card h2 { display: flex; align-items: baseline; gap: 10px; font-size: 15px; letter-spacing: 0.1em; text-transform: uppercase; color: var(--muted); font-weight: 600; }
.summary { margin: 4px 0 16px; color: var(--muted); font-size: 13px; }
.findings { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
.findings li { border: 1px solid var(--border); border-left-width: 3px; border-radius: 10px; background: var(--surface-2); padding: 11px 14px; font-size: 14px; overflow-wrap: anywhere; }
.findings li.problem { border-left-color: var(--problem); }
.findings li.warning { border-left-color: var(--warning); }
.findings li.note { border-left-color: var(--note); }
.empty { margin: 0; padding: 14px 16px; border: 1px dashed var(--border); border-radius: 10px; color: var(--muted); font-size: 14px; }
.empty.ok { border-color: rgba(111, 208, 140, 0.35); color: var(--ok); }
.chain { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
.chain li { display: grid; grid-template-columns: auto minmax(0, 1fr); align-items: center; gap: 10px; font-size: 14px; }
.chain .marker { width: 22px; height: 22px; border-radius: 50%; border: 1px solid var(--border); display: grid; place-items: center; color: var(--muted); font-size: 11px; font-variant-numeric: tabular-nums; }
.chain .skill { font-family: "ui-monospace", "SFMono-Regular", "Consolas", monospace; font-size: 13px; overflow-wrap: anywhere; }
.chain .next { color: var(--muted); font-size: 12px; }
.chain li.is-end .marker { border-color: rgba(111, 208, 140, 0.5); color: var(--ok); }
.broken { margin: 14px 0 0; padding: 0; list-style: none; display: grid; gap: 6px; }
.broken li { color: var(--problem); font-size: 13px; overflow-wrap: anywhere; }
.evals { width: 100%; border-collapse: collapse; font-size: 13px; }
.evals th, .evals td { text-align: left; padding: 8px 10px; border-bottom: 1px solid var(--border); vertical-align: top; }
.evals th { color: var(--muted); font-weight: 600; font-size: 11px; letter-spacing: 0.08em; text-transform: uppercase; }
.evals td { font-family: "ui-monospace", "SFMono-Regular", "Consolas", monospace; font-size: 12px; }
.evals tr:last-child td { border-bottom: 0; }
.toolbar { display: flex; flex-wrap: wrap; gap: 10px; align-items: center; margin: 4px 0 14px; }
.toolbar input, .toolbar select {
  appearance: none;
  background: var(--surface-2);
  color: var(--text);
  border: 1px solid var(--border);
  border-radius: 9px;
  padding: 8px 11px;
  font: inherit;
  font-size: 13px;
}
.toolbar input { flex: 1 1 220px; min-width: 0; }
.toolbar input:focus-visible, .toolbar select:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
.count { margin: 0 0 0 auto; color: var(--muted); font-size: 12px; font-variant-numeric: tabular-nums; }
.table-wrap { overflow-x: auto; border: 1px solid var(--border); border-radius: 12px; }
table.catalogue { width: 100%; border-collapse: collapse; font-size: 13px; }
.catalogue th { text-align: left; padding: 10px 14px; background: var(--surface-2); color: var(--muted); font-size: 11px; letter-spacing: 0.08em; text-transform: uppercase; font-weight: 600; white-space: nowrap; }
.catalogue td { padding: 11px 14px; border-top: 1px solid var(--border); vertical-align: top; }
.catalogue tbody tr:hover { background: rgba(255, 255, 255, 0.02); }
.catalogue .path { font-family: "ui-monospace", "SFMono-Regular", "Consolas", monospace; font-size: 12px; }
.catalogue .desc { color: var(--muted); min-width: 260px; }
.badge { display: inline-block; padding: 2px 8px; border-radius: 999px; border: 1px solid var(--border); background: var(--surface-2); color: var(--muted); font-size: 11px; letter-spacing: 0.04em; white-space: nowrap; }
.badge.active { color: var(--ok); border-color: rgba(111, 208, 140, 0.35); }
.badge.trial { color: var(--warning); border-color: rgba(217, 162, 74, 0.35); }
.badge.deprecated { color: var(--problem); border-color: rgba(244, 112, 103, 0.35); }
.dash { color: var(--muted); }
.footnote { margin-top: 28px; color: var(--muted); font-size: 12px; }
@media (max-width: 860px) {
  .panels { grid-template-columns: minmax(0, 1fr); }
}
@media (max-width: 720px) {
  body { padding: 28px 16px 60px; }
  .stats { grid-template-columns: repeat(2, minmax(0, 1fr)); }
}

/* Editorial: a light page. One headline, findings as a numbered ledger, pipeline as
   chips, eval coverage on one line, the same catalogue table. */
html.layout-editorial {
  color-scheme: light;
  --bg: #fbfaf7;
  --surface: #ffffff;
  --surface-2: #f4f1ea;
  --text: #1d1c19;
  --muted: #6f6a60;
  --border: #e4dfd4;
  --accent: #a2591c;
  --problem: #b3261e;
  --warning: #8a5a00;
  --note: #1f5d9c;
  --ok: #2f6b3f;
  --shadow: 0 1px 0 rgba(0, 0, 0, 0.02);
}
html.layout-editorial body { font: 16px/1.6 Georgia, "Iowan Old Style", "Times New Roman", serif; }
html.layout-editorial .eyebrow { letter-spacing: 0.22em; }
html.layout-editorial .masthead h1 { font-size: clamp(34px, 6vw, 54px); font-weight: 400; letter-spacing: -0.02em; }
html.layout-editorial .stats { gap: 0; border-top: 1px solid var(--border); border-bottom: 1px solid var(--border); margin: 22px 0 36px; }
html.layout-editorial .stat { background: none; border: 0; border-radius: 0; box-shadow: none; padding: 16px 18px 16px 0; }
html.layout-editorial .stat + .stat { border-left: 1px solid var(--border); padding-left: 18px; }
html.layout-editorial .stat .value { font-size: 26px; font-weight: 400; }
html.layout-editorial section.card { background: none; border: 0; border-radius: 0; box-shadow: none; padding: 0; }
html.layout-editorial section.card + section.card { margin-top: 40px; }
html.layout-editorial .panels { grid-template-columns: minmax(0, 1fr); }
html.layout-editorial .card h2 { font-family: "ui-sans-serif", "Segoe UI", system-ui, sans-serif; font-size: 12px; }
html.layout-editorial .findings { counter-reset: finding; gap: 0; }
html.layout-editorial .findings li { counter-increment: finding; background: none; border: 0; border-bottom: 1px solid var(--border); border-radius: 0; padding: 12px 0 12px 44px; position: relative; }
html.layout-editorial .findings li::before { content: counter(finding, decimal-leading-zero); position: absolute; left: 0; top: 13px; color: var(--muted); font-size: 12px; font-family: "ui-monospace", "Consolas", monospace; }
html.layout-editorial .findings li.problem { border-left: 0; }
html.layout-editorial .findings li.problem::before { color: var(--problem); }
html.layout-editorial .findings li.warning::before { color: var(--warning); }
html.layout-editorial .findings li.note::before { color: var(--note); }
html.layout-editorial .chain { display: flex; flex-wrap: wrap; gap: 8px; }
html.layout-editorial .chain li { display: inline-grid; grid-template-columns: auto auto; gap: 8px; border: 1px solid var(--border); border-radius: 999px; padding: 5px 12px 5px 6px; background: var(--surface-2); }
html.layout-editorial .chain .next { display: none; }
html.layout-editorial .table-wrap { border: 0; border-top: 1px solid var(--border); border-radius: 0; }
html.layout-editorial .catalogue th { background: none; border-bottom: 1px solid var(--border); }
html.layout-editorial .catalogue td { border-top: 0; border-bottom: 1px solid var(--border); }
html.layout-editorial .toolbar input, html.layout-editorial .toolbar select { border-radius: 0; border-width: 0 0 1px; background: none; }
`;

const FILTER_SCRIPT = `
(function () {
  var search = document.getElementById('filter-search');
  var type = document.getElementById('filter-type');
  var status = document.getElementById('filter-status');
  var sort = document.getElementById('filter-sort');
  var count = document.getElementById('filter-count');
  var body = document.querySelector('table.catalogue tbody');
  if (!search || !type || !status || !count || !body) return;
  var rows = Array.prototype.slice.call(body.querySelectorAll('tr.asset'));
  var total = rows.length;

  function apply() {
    var query = search.value.trim().toLowerCase();
    var shown = 0;
    for (var i = 0; i < rows.length; i++) {
      var row = rows[i];
      var text = row.textContent.toLowerCase();
      var visible =
        (query === '' || text.indexOf(query) !== -1) &&
        (type.value === 'all' || row.getAttribute('data-type') === type.value) &&
        (status.value === 'all' || row.getAttribute('data-status') === status.value);
      row.hidden = !visible;
      if (visible) shown++;
    }
    count.textContent = shown + ' of ' + total + ' assets';
  }

  function keyOf(row) {
    var cell = row.querySelector('.path');
    return cell ? cell.textContent.toLowerCase() : '';
  }

  function order() {
    var byType = sort && sort.value === 'type';
    rows.sort(function (a, b) {
      var left = (byType ? (a.getAttribute('data-type') || '') + ' ' : '') + keyOf(a);
      var right = (byType ? (b.getAttribute('data-type') || '') + ' ' : '') + keyOf(b);
      return left.localeCompare(right);
    });
    for (var i = 0; i < rows.length; i++) body.appendChild(rows[i]);
  }

  search.addEventListener('input', apply);
  type.addEventListener('change', apply);
  status.addEventListener('change', apply);
  if (sort) sort.addEventListener('change', function () { order(); apply(); });
  var initial = new URLSearchParams(location.search).get('q');
  if (initial) search.value = initial;
  order();
  apply();
})();
`;

const findingsSection = (findings) => {
  const { problems, warnings, notes } = findings;
  const all = [
    ...problems.map((text) => ({ kind: "problem", text })),
    ...warnings.map((text) => ({ kind: "warning", text })),
    ...notes.map((text) => ({ kind: "note", text })),
  ];
  return `
    <section class="card">
      <h2>Needs attention</h2>
      <p class="summary">${problems.length} problems, ${warnings.length} warnings, ${notes.length} notes</p>
      ${
        all.length === 0
          ? `<p class="empty ok">No problems — every asset validates.</p>`
          : `<ul class="findings">${all
              .map((finding) => `<li class="${finding.kind}">${escapeHtml(finding.text)}</li>`)
              .join("")}</ul>`
      }
    </section>`;
};

const pipelineSection = (pipeline) => {
  const { steps, end, stranded, problems } = pipeline;
  return `
    <section class="card">
      <h2>Pipeline</h2>
      <p class="summary">${end ? `Ends at ${escapeHtml(end)}` : "No single end"}</p>
      ${
        steps.length === 0
          ? `<p class="empty">No chain found${stranded.length ? ` — stranded: ${stranded.map(escapeHtml).join(", ")}` : ""}</p>`
          : `<ol class="chain">${steps
              .map((step, position) => {
                const last = step.next === null;
                return `<li${last ? ' class="is-end"' : ""}><span class="marker">${position + 1}</span><span><span class="skill">${escapeHtml(step.skill)}</span>${
                  last ? '<span class="next"> — the end of the chain</span>' : `<span class="next"> → ${escapeHtml(step.next)}</span>`
                }</span></li>`;
              })
              .join("")}</ol>`
      }
      ${
        problems.length
          ? `<ul class="broken">${problems.map((text) => `<li>${escapeHtml(text)}</li>`).join("")}</ul>`
          : ""
      }
      ${
        stranded.length
          ? `<p class="summary">Stranded: ${stranded.map((assetPath) => `<span class="badge deprecated">${escapeHtml(assetPath)}</span>`).join(" ")}</p>`
          : ""
      }
    </section>`;
};

const evalsSection = (evals, evalTasks, unrecorded) => `
    <section class="card">
      <h2>Eval coverage</h2>
      <p class="summary">${evals.length} recorded result${evals.length === 1 ? "" : "s"} of ${evalTasks} task${evalTasks === 1 ? "" : "s"}</p>
      ${
        unrecorded.length
          ? `<p class="summary">Awaiting a first result: ${unrecorded.map(escapeHtml).join(", ")}</p>`
          : ""
      }
      ${
        evals.length === 0
          ? `<p class="empty">No eval results recorded.</p>`
          : `<div class="table-wrap"><table class="evals">
        <thead><tr><th>Task</th><th>Asset</th><th>Recorded</th><th>Model</th><th>Harness</th></tr></thead>
        <tbody>${evals
          .map(
            (entry) =>
              `<tr><td>${escapeHtml(entry.task)}</td><td>${escapeHtml(entry.asset)}</td><td>${escapeHtml(entry.recorded)}</td><td>${escapeHtml(entry.model)}</td><td>${escapeHtml(entry.harness)}</td></tr>`,
          )
          .join("")}</tbody>
      </table></div>`
      }
    </section>`;

const catalogueSection = (catalogue) => {
  const types = [...new Set(catalogue.map((row) => row.type))].sort();
  return `
    <section class="card">
      <h2>Catalogue</h2>
      <p class="summary">One row per INDEX.md entry</p>
      <div class="toolbar">
        <input id="filter-search" type="search" placeholder="Search name, path or description…" aria-label="Search the catalogue" />
        <select id="filter-type" aria-label="Filter by type">
          <option value="all">All types</option>
          ${types.map((type) => `<option value="${escapeHtml(type)}">${escapeHtml(type)}</option>`).join("")}
        </select>
        <select id="filter-status" aria-label="Filter by status">
          <option value="all">All statuses</option>
          <option value="active">active</option>
          <option value="trial">trial</option>
          <option value="deprecated">deprecated</option>
        </select>
        <select id="filter-sort" aria-label="Sort by">
          <option value="name">Sort: name</option>
          <option value="type">Sort: type</option>
        </select>
        <p class="count" id="filter-count">${catalogue.length} of ${catalogue.length} assets</p>
      </div>
      ${
        catalogue.length === 0
          ? `<p class="empty">The catalogue is empty — nothing is listed yet.</p>`
          : `<div class="table-wrap"><table class="catalogue">
        <thead><tr><th>Type</th><th>Name</th><th>Description</th><th>Harnesses</th><th>Status</th><th>Last mentioned</th></tr></thead>
        <tbody>${catalogue
          .map((row) => {
            const harnesses = row.harnesses && row.harnesses.length ? row.harnesses.map(escapeHtml).join(", ") : "any";
            return `<tr class="asset" data-type="${escapeHtml(row.type)}" data-status="${escapeHtml(row.status)}">
          <td><span class="badge">${escapeHtml(row.type)}</span></td>
          <td><span class="path">${escapeHtml(row.path)}</span></td>
          <td class="desc">${escapeHtml(row.description || "—")}</td>
          <td>${harnesses === "any" ? '<span class="dash">any</span>' : harnesses}</td>
          <td><span class="badge ${escapeHtml(row.status)}">${escapeHtml(row.status)}</span></td>
          <td>${row.lastMentioned ? escapeHtml(row.lastMentioned) : '<span class="dash">—</span>'}</td>
        </tr>`;
          })
          .join("")}</tbody>
      </table></div>`
      }
    </section>`;
};

/**
 * render(data, { layout = "signal" } = {}) → string
 *
 * The whole page: stats, findings, pipeline, eval coverage, catalogue. `layout` picks
 * the stylesheet branch (`layout-signal` or `layout-editorial`); both share the markup.
 */
export function render(data, { layout = "signal" } = {}) {
  const chosen = LAYOUTS.has(layout) ? layout : "signal";
  const { stats, findings, pipeline, evals, evalTasks = evals.length, evalsUnrecorded = [], catalogue } = data;
  const island = JSON.stringify(
    catalogue.map((row) => ({ type: row.type, name: row.name, status: row.status, harnesses: row.harnesses })),
  ).replace(/</g, "\\u003c");

  return `<!doctype html>
<html lang="en" class="layout-${chosen}">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>PerAc workspace report</title>
<style>${STYLES}</style>
</head>
<body>
<header class="masthead">
  <div>
    <p class="eyebrow">PerAc workspace</p>
    <h1>Workspace report</h1>
  </div>
  <p class="meta">${stats.assets} assets · ${stats.problems} problems · ${stats.harnesses} harnesses</p>
</header>

<div class="stats">
  <div class="stat"><span class="value">${stats.assets}</span><span class="label">assets</span></div>
  <div class="stat"><span class="value">${stats.skills}</span><span class="label">skills</span></div>
  <div class="stat"><span class="value">${stats.harnesses}</span><span class="label">harnesses</span></div>
  <div class="stat${stats.problems ? " is-problem" : ""}"><span class="value">${stats.problems}</span><span class="label">problems</span></div>
</div>

<div class="panels">
  ${findingsSection(findings)}
  ${pipelineSection(pipeline)}
</div>

${evalsSection(evals, evalTasks, evalsUnrecorded)}
${catalogueSection(catalogue)}

<p class="footnote">Generated by <code>node bin/perac report</code> from INDEX.md, the asset folders, evals/results and the check rules. The filters run in this page; no request leaves it.</p>

<script type="application/json" id="report-data">${island}</script>
<script id="filter-script">${FILTER_SCRIPT}</script>
</body>
</html>
`;
}
