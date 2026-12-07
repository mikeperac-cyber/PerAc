# Agents

One markdown file per sub-agent: `<name>.md` with frontmatter and a short operating brief.

```yaml
---
name: release-notes
description: Use when assembling release notes from a range of commits.
tools: Read, Grep, Glob, Bash
model: inherit
---
```

## Add one

Copy `agents/_template.md` to `agents/<name>.md`, fill in the frontmatter and sections below,
add a row to `INDEX.md`, and run `perac check` (then `perac sync --apply` to link).

## What goes in the body

- **Role** — one line on what this agent owns.
- **Process** — the steps it should follow, in order.
- **Rules** — what it must not do (edit outside scope, invent data, push).
- **Output** — the shape of the result it returns.

Keep the file short. An agent definition is a brief, not documentation; if it needs long
reference material, put that in a skill and have the agent invoke it.

## Rules

- `name` matches the filename without `.md`.
- `description` says *when* to delegate, not just what the agent is.
- `tools` is an optional allowlist of tool names; omit it to inherit everything.
- `_template.md` is never linked into a harness.
