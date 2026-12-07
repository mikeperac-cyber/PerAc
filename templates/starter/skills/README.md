# Skills

A skill is a folder with a `SKILL.md` (YAML frontmatter + instructions) and anything it
needs beside it.

```
skills/pdf-tools/
├── SKILL.md
├── scripts/         # optional runnable helpers
└── references/      # optional long-form material loaded on demand
```

## Add one

Copy `skills/_template/` to `skills/<name>/`, fill in `SKILL.md`, and add a row to
`INDEX.md`. Keep the body task-shaped: when to use it, the steps, the pitfalls, and what
"done" looks like. Then verify and sync:

```bash
perac check
perac budget
perac sync --apply
```

## Rules

- Folder name, frontmatter `name` and the `INDEX.md` row must agree.
- `description` starts with a trigger ("Use when …") and stays under 1024 characters.
- No secrets, no absolute machine paths.
- `perac check` enforces these rules and `INDEX.md` parity.

`_template/` is the starting point and is never linked into a harness.
