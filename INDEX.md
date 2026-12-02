# Index

Every asset in this repo, one row each. `scripts/new.mjs` appends rows; `scripts/check.mjs`
fails if a skill, agent, MCP server or plugin is missing from this table.

| Type   | Name      | Path                | What it's for                                              | Harnesses |
| ------ | --------- | ------------------- | ---------------------------------------------------------- | --------- |
| skill  | _template | skills/_template    | Starting point for a new skill                             | —         |
| agent  | _template | agents/_template.md | Starting point for a new sub-agent                          | —         |
| mcp    | _template | mcp/_template       | Minimal stdio MCP server (TypeScript) with one `echo` tool  | —         |
| plugin | _template | plugins/_template   | Starting point for a bundle of skills/agents/MCP servers    | —         |
| skill  | librarian | skills/librarian    | Use when a task might already have an asset in this workspace | —         |
