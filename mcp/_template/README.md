# mcp-template

Minimal stdio MCP server: one `echo` tool. Copy it with `node scripts/new.mjs mcp <name>`.

## Build and run

```bash
bun install
bun run check     # typecheck only
bun run build     # emits dist/
node dist/index.js
```

The server exits when stdin closes. It prints nothing to stdout except protocol frames.

## Register it with a harness

Claude Code (`~/.claude.json` or project `.mcp.json`):

```json
{
  "mcpServers": {
    "template": {
      "command": "node",
      "args": ["<path to repo>/mcp/_template/dist/index.js"]
    }
  }
}
```

## Next steps when you copy this

1. Rename `SERVER_NAME` and `package.json#name` to the real tool name.
2. Replace the `echo` tool with the real one(s). Keep one clear responsibility per tool.
3. Read credentials from `process.env` and list the variable names below.
4. Document every tool in this README.

## Environment

None. If you add any, name them here (`EXAMPLE_API_KEY`) and never commit values.
