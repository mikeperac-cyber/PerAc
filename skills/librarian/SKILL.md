---
name: librarian
description: Use when a task might already have a skill, sub-agent or MCP server in the PerAc workspace — find and load the matching asset instead of improvising the procedure.
pipeline: none
---

# Librarian

This workspace holds reusable skills, sub-agents and MCP servers. Before solving a task
from scratch, check whether one already exists.

## When to use

- The task is a procedure you have likely done before (reviewing, releasing, drafting,
  debugging a familiar class of problem).
- The user mentions a tool or workflow that sounds like it belongs to this workspace.
- You are about to invent a long procedure that a short skill might already describe.

Skip it for one-off work on the current files, where no reusable procedure is involved.

## Find the asset

Work from the index down; do not read every file.

1. Read `INDEX.md` — one row per asset with its description.
2. If nothing obvious matches, search the descriptions only:
   `grep -i "<keyword>" INDEX.md`, then `grep -rl -i "<keyword>" skills/*/SKILL.md agents/*.md`.
3. Read the `SKILL.md` or agent file of the single best match.
4. If two match, read both frontmatter blocks and pick by `description`, not by name.

## Use it

- A **skill**: follow its `## Steps`. Run its scripts from the skill's own folder, so
  relative paths resolve (`node skills/<name>/scripts/<script>.mjs`).
- An **agent**: delegate with the agent's name and a prompt containing the concrete inputs
  it needs — it does not see this conversation.
- An **MCP server**: it must be registered with the harness first; check with
  `node scripts/mcp-test.mjs` before assuming its tools are available.

## Rules

- Load only what the task needs; never paste the repo into context.
- The asset's instructions apply to its scope — if the task drifts outside it, stop
  following it and say so.
- If nothing matches, say what you looked for and offer to add an asset, rather than
  silently doing the work twice.
- If an asset is wrong or stale, fix it in this repo instead of working around it.
