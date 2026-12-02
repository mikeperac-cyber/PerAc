# Plugins

A plugin is a named bundle: the skills, agents and MCP servers that ship together.

```
plugins/content-ops/
├── plugin.json
└── README.md
```

`plugin.json`:

```json
{
  "name": "content-ops",
  "version": "0.1.0",
  "description": "Drafting, editing and publishing helpers.",
  "skills": ["skills/longform-editing", "skills/seo-check"],
  "agents": ["agents/editor", "agents/fact-checker"],
  "mcp": ["mcp/notes"],
  "harnesses": ["claude", "codex"]
}
```

Paths are repo-relative so the bundle stays valid wherever this repo is cloned.
`scripts/check.mjs` verifies that every referenced path exists.

## Add one

```bash
node scripts/new.mjs plugin content-ops
```

Plugins hold no content of their own — the assets stay in their own folders and are
listed here so a harness can install the whole set at once.
