# Harness setup

The repo stays the source of truth. Harnesses get links, not copies.

## What `link.mjs` does

| Source                    | Target                          | Link kind            |
| ------------------------- | ------------------------------- | -------------------- |
| `skills/<name>/`          | `~/.claude/skills/<name>`       | directory junction   |
| `agents/<name>.md`        | `~/.claude/agents/<name>.md`    | symlink → hardlink   |

`_`-prefixed names are skipped. Default is a dry run; pass `--apply` to create links.
If a target already exists it is left alone; `--force` replaces it only when the existing
target is itself a symlink.

## Windows notes

- Directory links are created as **junctions**, which do not need administrator rights.
- File symlinks may need Developer Mode or elevation, so the script falls back to a hard
  link, then to a copy (reported in the output). A copy will drift — re-run `--apply`
  after pulling changes if you see `copy` in the report.
- Paths are written absolute; recreating links after moving the repo is expected.

## Adding a harness

Add an entry to the `targets` list at the top of `scripts/link.mjs`:

```js
{ label: "codex", skills: "~/.codex/skills", agents: "~/.codex/agents" }
```

Keep the destination inside the user's home directory and keep `_`-prefixed assets out.
Harness-wide config (settings, hooks, instruction files) is not linked automatically —
copy the sample from `harness/<harness>/` into place and edit it, since those files
usually need machine-specific paths.

## Unlinking

Remove the entry from `~/.claude/skills` or `~/.claude/agents`. Junctions and symlinks
are safe to delete — the repo content is untouched. Do not delete a `copy` target before
confirming it contains no local edits.

## Claude Code

- `harness/claude/settings.json` — sample permissions block to merge into
  `~/.claude/settings.json`.
- `harness/claude/hooks.example.json` — a `PostToolUse` hook that runs the repo checker
  after edits; merge it into the `hooks` key and fix the script path.

## Codex

`harness/codex/AGENTS.md` is a sample project-instruction file that points Codex at this
repo's skills and agents. Copy it to the root of whatever project you are working in, or
keep it in the repo and reference it.
