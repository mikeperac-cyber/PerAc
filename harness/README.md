# Harness

Config that makes a harness load the assets in this repo.

| Folder    | Contains                                                          |
| --------- | ----------------------------------------------------------------- |
| `claude/` | Sample `settings.json` and a `PostToolUse` hook example            |
| `codex/`  | Sample `AGENTS.md` pointing Codex at this repo's skills and agents |

These files are **samples**, not live config. Copy the parts you want into the harness's
real location (`~/.claude/settings.json`, a project's `AGENTS.md`) and adjust paths —
they are not linked automatically because they usually need machine-specific values.

Anything that would contain a local path, key or machine name goes in a sibling
`*.local.json`, which git ignores.

See [../docs/harness-setup.md](../docs/harness-setup.md) for the linking flow.
