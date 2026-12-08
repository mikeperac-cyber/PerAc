---
name: skill-craft
description: Use when authoring, tuning, or retiring a PerAc skill, agent, or plugin — scaffold assets, measure token budgets, disambiguate triggers, and validate eval or route coverage.
---

# Skill Craft

Every asset in a PerAc workspace competes for two scarce resources: standing context tokens and trigger precision. A poorly scoped skill wastes context on every turn or steals routing matches from neighbours. Craft assets intentionally, test their triggers, and retire dead weight cleanly.

## When to use

- Creating a new skill, sub-agent, or plugin bundle in a PerAc workspace.
- Sharpening a vague or overlapping `Use when ...` description that causes routing misses or budget collisions.
- Auditing eval task coverage, routing accuracy, or retiring an unused asset.

Do not use this merely to locate and run an existing asset (`skills/librarian`), or for a read-only pre-commit audit of someone else's changes (`agents/asset-auditor`).

## Process

1. Check before creating so you never duplicate existing tooling:
   - Run `perac guide --task "<intended workflow>"` or inspect `INDEX.md` (see `skills/librarian`) to verify no existing asset already covers the need.
2. Scaffold clean structure using the CLI rather than hand-writing inconsistent boilerplate:
   - Run `perac new skill <name> --description "Use when <trigger> — <outcome>." --with-eval` (or `agent` / `plugin`).
   - Use `--harnesses claude,codex,cursor,gemini` when scoping harness targets; omit for all harnesses (`—`).
3. Author the `description` as a sharp routing signal:
   - Start with `Use when ...`, name the concrete situation and deliverables, and avoid generic filler that overlaps neighbouring assets.
   - Keep `description` concise (well under 1024 chars) to minimize standing token cost in `perac budget`.
4. Keep the body crisp and operational (`## When to use`, `## Process`, `## Rules`, `## Output`):
   - State explicit disambiguation ("Do not use this when ...") pointing at adjacent assets.
   - Cite real commands, concrete checks, and observable pass criteria; keep long references in `references/` only when needed.
5. Add or refine verification coverage:
   - Either add a focused eval task in `evals/tasks/<name>.md` (`## Prompt` and `## Pass criteria` testing behavior with vs. without the asset) or justify an intentional `evals: none` waiver in frontmatter.
   - Add at least two realistic human-phrased prompt expectations to `evals/routes/` (`- <prompt> -> skills/<name>`).
6. Run the full PerAc verification loop before syncing or committing:
   - `perac check` (must exit 0 with zero problems)
   - `perac budget --threshold 0.5` (verify token footprint and zero collisions)
   - `perac route --check` and `perac route --min 0.85` (verify offline lexical routing precision; run `perac route --model <model>` when an LLM is available)
   - `perac eval check` and `perac guide --json`
   - Run `perac evolve propose` (dry-run) if collisions or misses appear, and preview harness changes with `perac sync` before running `perac sync --apply`.
7. Retire obsolete or unused assets responsibly: run `perac usage --unused` and `perac prune` (dry-run first) before marking `deprecated` in `INDEX.md` (`perac prune --apply`) and removing them from active `profiles/*.json`.

## Rules

- Always keep `name` identical to the skill folder (or agent `.md` stem, or plugin folder) and keep `INDEX.md` description verbatim with frontmatter or `plugin.json`.
- Never commit secrets, machine-specific absolute paths, or dangling cross-references.
- Never run `perac sync --apply`, `perac prune --apply`, or `perac evolve apply --apply` without reviewing dry-run output first.

## Output

```markdown
## Asset Summary
- Path: `<type>/<name>` (under `skills/`, `agents/`, or `plugins/`)
- Trigger: `<description>`
- Coverage: <evals/tasks/<name>.md | evals: none> + <route cases count>

## Verification Results
- `perac check` -> exit <code>
- `perac budget --threshold 0.5` -> <tokens> tokens, <N> collisions
- `perac route --min 0.85` -> <accuracy>% (<right>/<total>)
- `perac eval check` -> exit <code>
```
