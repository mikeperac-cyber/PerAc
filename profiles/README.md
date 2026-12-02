# Profiles

A profile is a named subset of the workspace that one kind of project should load.
`link.mjs --profile <name>` links only what the profile lists, instead of everything.

```json
{
  "description": "Web app work: planning, review, local MCP servers.",
  "skills": ["librarian", "code-review"],
  "agents": ["release-notes"],
  "mcp": []
}
```

- `"*"` means every asset of that type; `[]` means none.
- Names must exist — the checker fails on a typo rather than silently linking nothing.
- Paths are not needed: names resolve inside `skills/`, `agents/` and `mcp/`.

## Use

```bash
node scripts/link.mjs --profile web --dest .claude          # dry run, project-local
node scripts/link.mjs --profile web --dest .claude --apply  # link into this project
node scripts/link.mjs --profile web --apply                 # link into ~/.claude
```

Project-local linking (a `.claude/` folder inside a repo) keeps global sessions clean.
Add that folder to the project's `.gitignore` unless you want the links shared.

`mcp` entries describe intent for MCP servers; register them with
`node scripts/mcp-test.mjs --write <file>`.
