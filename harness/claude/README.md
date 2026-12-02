# Claude Code harness

Sample files only — copy what you need into `~/.claude/`.

- **`settings.json`** — permissions block. Merge the `permissions` key into your real
  settings rather than replacing the whole file.
- **`hooks.example.json`** — runs `scripts/check.mjs --quiet` after every edit. Merge it
  into the `hooks` key and replace `<path to repo>` with this repo's absolute path
  (`node "$PWD/scripts/check.mjs"` does not expand inside hooks; write the path out).

Skills and agents are linked by `scripts/link.mjs`, not copied:

```bash
node scripts/link.mjs --apply
# ~/.claude/skills/<name>      -> skills/<name>
# ~/.claude/agents/<name>.md   -> agents/<name>.md
```

Restart Claude Code (or start a new session) after linking; the skill list is read at
startup.
