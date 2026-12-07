---
name: implementation-plan
description: Use when a change spans several files, steps or people — produce an ordered, verifiable implementation plan with the first concrete step, risks and stop conditions.
evals: none
---

# Implementation plan

A plan is not a restatement of the work. Its job is to make the order obvious, make every
step verifiable, and make it clear when to stop and ask. A good plan lets someone else pick
up the work and lets you notice halfway through that an assumption was wrong.

## When to use

- The change touches three or more files, or more than one system (code, schema, config).
- The work needs a migration, a data change, or a coordinated deploy.
- Someone else will implement or review it, or it spans sessions.
- The order matters: later steps depend on earlier ones.
- You are unsure enough that writing the steps would expose the uncertainty.

Skip it for a one-file change with one obvious step. A plan for "rename this function" is
ceremony, and ceremony trains people to ignore plans.

## Steps

1. Take the problem, constraints, success criteria and chosen approach from the earlier
   skills. If any are missing and the change is big enough to need a plan, fill them in now —
   a plan built on an unframed problem plans the wrong work confidently.
2. Decide the shape of the end state first: what exists when this is done — files, endpoints,
   tables, behaviour. Then the steps are a path to that shape, not a grab bag.
3. Order steps so each one leaves the tree working: no step depends on a step three lines
   later, and no step leaves tests red for long. Where a big change cannot land in one piece,
   plan a temporary compatibility path (both old and new exist) and a step that removes it.
4. Make every step verifiable: name the command or observation that proves the step worked —
   a test that goes green, a response with the right body, a page that loads, a migration that
   applies and rolls back. A step with no check is a hope.
5. Make each step small enough to review and revert alone. If a step would be a 600-line
   diff, split it.
6. Write the first step concretely: the file, the function, the exact first edit. The plan
   should let someone start without deciding anything.
7. List the risks with their signals: what could be wrong (a library behaves differently, a
   caller we did not find, data that does not fit), how you would notice (a failing test, an
   unexpected diff), and what you would do. Risks without signals are decoration.
8. Write the stop conditions: the points where the plan assumes something and you should stop
   and ask instead of pushing on. "If the schema needs a backfill, stop and confirm the
   window" is worth more than a section on "communication".
9. Keep the plan in a file or an issue, not only in chat, and tick steps off as they land so
   the next reader knows where the work actually stands.

## Output

```markdown
## End state
<what exists when done>

## Steps
1. <action> — verify: `<command>` / <observation>
2. ...

## Risks
- <risk> — signal: <how you'd notice> — response: <what you'd do>

## Stop and ask
- <condition>
```

## Pitfalls

- A plan that is a list of topics ("update the API, fix the tests, update docs") with no
  order and no checks. That is a wish list.
- Steps that are all in one commit. Then the plan does not describe how the work lands.
- A migration with no backfill plan and no rollback. The plan is where that gap is cheap to
  find.
- Planning past the uncertainty instead of naming it. If step 4 might be impossible, say so in
  the risks, not in a footnote.
- Never updating the plan. A stale tick list misleads worse than no plan.

Next in the pipeline: `skills/code-review`.
