# mcp-perac

A stdio MCP server over this workspace's catalogue. It lets an agent ask "is there already
an asset for this?" with a tool call instead of reading `INDEX.md` by hand, which is what the
`librarian` skill otherwise has to do. Every tool runs one of the repo's own commands with
`--json`, so its answers cannot drift from `node bin/perac`.

## Tools

| Tool | Runs | Returns |
| --- | --- | --- |
| `find_asset` | `scripts/find.mjs` | ranked assets for a task description |
| `read_asset` | reads the file | the full text of `skills/<name>` or `agents/<name>` |
| `asset_budget` | `scripts/budget.mjs` | token cost per asset and profile, overlapping descriptions |
| `asset_changelog` | `scripts/changelog.mjs` | commits that changed one asset |
| `check_workspace` | `scripts/check.mjs` | the validation problems, warnings and notes |

All five are read-only.

## Build and run

```bash
bun install
bun run check     # typecheck only
bun run build     # emits dist/
node dist/index.js
```

The server exits when stdin closes. It prints nothing to stdout except protocol frames.

## Register it with a harness

```bash
node scripts/mcp-test.mjs perac                    # handshake and list the tools
node scripts/mcp-test.mjs perac --register --apply # write it into the harness config
```

or by hand (`~/.claude.json` or a project `.mcp.json`):

```json
{
  "mcpServers": {
    "perac": {
      "command": "node",
      "args": ["<path to repo>/mcp/perac/dist/index.js"]
    }
  }
}
```

## Environment

| Variable | Meaning |
| --- | --- |
| `PERAC_ROOT` | Repo root to read, when `dist/` has been copied out of the repo. Optional. |
