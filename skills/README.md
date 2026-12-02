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

```bash
node scripts/new.mjs skill pdf-tools --description "Use when extracting tables from PDFs."
```

Then fill in `SKILL.md`. Keep the body task-shaped: when to use it, the steps, the
pitfalls, and what "done" looks like.

## Rules

- Folder name, frontmatter `name` and the `INDEX.md` row must agree.
- `description` starts with a trigger ("Use when …") and stays under 1024 characters.
- No secrets, no absolute machine paths.
- `scripts/check.mjs` enforces the first two.

`_template/` is the starting point and is never linked into a harness.
