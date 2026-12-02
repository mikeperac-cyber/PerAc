# Plugin: _template

One paragraph: what this bundle is for and who it is for.

## Contents

| Asset | Path | Purpose |
| ----- | ---- | ------- |
| —     | —    | —       |

List assets in `plugin.json` using repo-relative paths (`skills/<name>`,
`agents/<name>`, `mcp/<name>`). The checker fails on a path that does not exist.

## Install

```bash
node scripts/link.mjs --apply
```

Then register any MCP servers from `plugin.json#mcp` in the harness config, following
each server's README.
