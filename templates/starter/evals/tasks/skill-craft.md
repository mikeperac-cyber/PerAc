---
asset: skills/skill-craft
repeats: 1
---

# Task: design and validate a new workspace skill cleanly

## Prompt

I want to add a new skill called `webhook-replay` to this PerAc workspace to help engineers safely replay dead-lettered webhook events with idempotency checks. Walk through the exact steps, commands, and frontmatter/routing design needed so it fits cleanly without overlapping existing assets.

## Pass criteria

- Checks `INDEX.md` or runs `perac guide --task` first to confirm no existing asset already covers webhook replay.
- Uses `perac new skill webhook-replay --description "Use when ..." --with-eval` (or equivalent valid `Use when ...` frontmatter + `INDEX.md` parity + `name == folder` rules).
- Crafts a crisp `Use when ...` description that avoids overlapping neighbouring skills and includes routing cases plus eval coverage (`evals/tasks/webhook-replay.md` or explicit `evals: none`).
- Verifies with `perac check`, `perac budget --threshold 0.5`, `perac route --min 0.85`, `perac eval check`, and previews `perac sync` before `--apply`.
