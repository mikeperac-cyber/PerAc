# AGENTS.md (Codex sample)

Copy this into the root of a project you use Codex in, and edit the paths.

## Personal workspace

My reusable agent material lives in the `PerAc` repo:

- Skills: `<path to repo>/skills/` — each folder has a `SKILL.md`.
- Sub-agents: `<path to repo>/agents/` — each file is a brief.
- MCP servers: `<path to repo>/mcp/` — TypeScript, stdio.

Before starting a task, check whether a skill in that repo covers it and read the
matching `SKILL.md` instead of improvising the procedure.

## Working rules

- Read the relevant files before editing; do not rewrite a file you have not read.
- Match the project's existing style, package manager and scripts.
- Run the project's own check after edits, and report the actual result.
- Never commit, push or deploy unless asked.
- Keep secrets in untracked env files; never print them.
