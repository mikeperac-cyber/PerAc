---
name: _template
description: Use when <the situation that should trigger this skill>. <One more sentence on what it produces.>
---

# Template skill

One paragraph on the outcome: what the agent should be able to do after reading this.

## When to use

- <concrete trigger>
- <concrete trigger>

Do not use this when <the nearby case this skill is wrong for>.

## Steps

1. <first concrete action, including the command or file it touches>
2. <next action>
3. Verify: <the check that proves the step worked>

## Pitfalls

- <the mistake that looks fine but isn't>
- <the platform-specific detail>

## Reference

Long material belongs in `references/` and is read only when needed. Runnable helpers go
in `scripts/` and are invoked by relative path, e.g. `node scripts/extract.mjs <file>`.
