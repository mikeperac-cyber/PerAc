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

An asset is only linked into a harness its `INDEX.md` row claims (see the Harnesses
column in [conventions.md](conventions.md)): a row reading `claude` is skipped for
`--target codex`, and the run says which ones it skipped.

## Windows notes

- Directory links are created as **junctions**, which do not need administrator rights.
- File symlinks may need Developer Mode or elevation, so the script falls back to a hard
  link, then to a copy (reported in the output). A copy will drift — re-run `--apply`
  after pulling changes if you see `copy` in the report.
- Paths are written absolute; recreating links after moving the repo is expected.

## Adding a harness

Add one entry to `TARGETS` in `scripts/lib/harness-target.mjs`:

```js
cursor: {
  name: "cursor",
  root: () => path.join(os.homedir(), ".cursor"),
  asset: standardAsset,            // skills/<name>, agents/<name>.md
  mcps: null,                      // or a function returning its JSON config file
  settings: null,
  instructions: null,
  sample: {},
},
```

`link.mjs`, `doctor.mjs`, `harness.mjs` and `mcp-test.mjs` all read that map, so a new
target needs no script edits: `--target cursor` works immediately for linking, checking
and applying config. Use `standardAsset` unless the harness lays assets out differently.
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

## One command

A fresh clone is wired by:

```bash
node bin/perac init            # dry run: what would change
node bin/perac init --apply    # link, enable the hook, verify
```

It runs `link.mjs`, turns on the `pre-commit` hook (`core.hooksPath hooks`), then runs
`doctor.mjs` and `check.mjs`, and exits non-zero if any step failed. A `core.hooksPath`
that already points somewhere else is left alone rather than overwritten.

## Profiles

Linking everything into `~/.claude` means every skill loads in every session. A profile named
in `profiles/<name>.json` limits what gets linked:

```bash
node scripts/link.mjs --profile web --dest .claude --apply
node scripts/link.mjs --profile build --apply        # the whole build pipeline
```

Use a project-local `.claude/` for work that only applies to one repo; use `~/.claude` for
the assets you want everywhere. A profile is the answer to "which assets does this kind of
project actually need", so add one per kind of work rather than one per project. A plugin
in `plugins/<name>/` bundles the same set for a harness that installs bundles.

## Import

To adopt what already lives in `~/.claude`, run a dry run first:

```bash
node scripts/link.mjs --import              # show what would move
node scripts/link.mjs --import --apply      # copy in, then link back
```

Originals are moved to `~/.claude/.perac-backup/<timestamp>/`, so the change is
reversible; anything already inside the repo or conflicting with an existing asset is
skipped and reported. `node scripts/doctor.mjs --backups` lists what was replaced and
when, so an old settings file is findable instead of a name you have to guess.

## Doctor

`node scripts/doctor.mjs` verifies the wiring, not the content: dangling links, links
pointing outside the repo, copies that drifted (Windows falls back to a copy when a symlink
is unavailable), assets whose `INDEX.md` row belongs to another harness, assets marked
`deprecated` that are still linked, MCP servers that are built but unregistered, and
entries in the harness that the repo does not know about.
It takes the same `--target` and `--dest` as `link.mjs`. Run it after moving the repo or
pulling changes. When the repo ships `hooks/pre-commit` and `core.hooksPath` is unset, it
warns once and names the fix (`node bin/perac init`) instead of silently checking nothing. Foreign entries are summarised; `--verbose` lists them, and `--import`
adopts them into the repo.

`--fix` repairs the two states it can repair safely — an identical copy is renamed to
`<path>.bak-<timestamp>` before the link is created, and a dangling link is removed
before re-linking. It lists what it would do; add `--apply` to do it.

## Canonical settings

`harness/claude/settings.json` and `hooks.example.json` are the canonical config. Merge them
into the live file additively (your local keys are kept, canonical keys win):

```bash
node scripts/harness.mjs diff claude           # what differs
node scripts/harness.mjs apply claude          # dry run
node scripts/harness.mjs apply claude --apply  # write, with a timestamped .bak
node scripts/harness.mjs apply codex --dest ./AGENTS.md --apply
```

Each written file keeps a `.bak-<timestamp>` beside it; `doctor.mjs --backups` is the
audit of those. A backup whose name carries a timestamp is dated; one that does not (an
older `.bak-doctor`) is shown as `suffix "doctor"` rather than a guessed date.

## MCP servers

`node scripts/mcp-test.mjs` starts each server in `mcp/`, does the initialize/tools/list
handshake, and reports the tools it exposes — a server that fails to start otherwise only
shows up as a broken tool mid-task. Build first (`cd mcp/<name> && bun run build`).

Registering is a separate step, because an MCP server is a config entry and not a link:

```bash
node scripts/mcp-test.mjs --register            # dry run: what would be registered
node scripts/mcp-test.mjs --register --apply    # merge into ~/.claude.json
node scripts/mcp-test.mjs --register --dest ./config.json --apply   # another file
```

The merge is additive and keeps a backup; a server that fails the handshake is never
registered. Codex keeps servers in `~/.codex/config.toml`, so it has no JSON target: the
script prints the `[mcp_servers.<name>]` block to paste, and `doctor.mjs` reports a
server that is built but unregistered.

## Other harnesses

`link.mjs` only knows Claude and Codex. For anything else, `export.mjs` writes the same
skills in that tool's own shape, from the one source:

```bash
node scripts/export.mjs cursor --out ../my-app      # ../my-app/.cursor/rules/<skill>.mdc
node scripts/export.mjs agents-md --out ../my-app   # ../my-app/AGENTS.md, every skill inline
node scripts/export.mjs gemini --profile build      # GEMINI.md from a profile
```

An export is a generated copy: regenerate it when a skill changes, and do not edit it
(deprecated assets are left out). It ignores the `Harnesses` column, which names the
harnesses `link.mjs` knows, not a promise about other tools.
