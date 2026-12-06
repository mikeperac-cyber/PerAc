# MCP servers

One folder per server. Each is a standalone TypeScript package that speaks MCP over stdio.

```
mcp/notes/
├── package.json     # name: mcp-notes, scripts: build / start / check
├── tsconfig.json
├── src/index.ts
└── README.md        # tools it exposes + how to register it
```

## Add one

```bash
node scripts/new.mjs mcp notes
cd mcp/notes && bun install && bun run check
```

## Rules

- The server writes protocol traffic to **stdout**; logs and diagnostics go to **stderr**.
- Tool names are `snake_case`; every tool has a title, a description and a zod input
  schema with a `.describe()` on each field.
- Never read credentials from the repo. Read them from `process.env` and document the
  variable names in the server's README.
- `require("node:...")` only — no shelling out unless the tool genuinely needs it, and
  never with unsanitised input.

`_template/` is a working server with a single `echo` tool. It is skipped by the checker
and is never linked.

`perac/` is the one real server: it exposes the catalogue (find, read, budget, history,
check) to an agent by running this repo's own commands with `--json`. It shells out with a
fixed script, `execFile` and schema-validated arguments, which is the case the rule above
allows.
