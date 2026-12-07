---
name: problem-frame
description: Use when a request is vague, overloaded or already assumes a solution — turn it into a problem statement with constraints, success criteria and explicit non-goals before any design or code.
evals: none
---

# Problem framing

Most wasted work is not bad code. It is good code for the wrong problem. Framing is the
cheap step that makes everything after it cheaper: a problem small enough to test, written
somewhere the user can disagree with, before anyone designs or writes code.

## When to use

- The request is one sentence with no constraints, or several features in one breath.
- The request names a solution ("add a Redis cache", "switch to tRPC") without the problem
  that solution is meant to fix.
- Two plausible readings exist and the user has not picked one.
- You notice yourself about to say "I'll start and see what happens".

Skip it for a small, literal request whose problem is already visible — fixing one null check
does not need a framing document. The test is whether a wrong guess would cost an hour or more.

## Steps

1. Write the problem as one observable sentence: who is stuck, doing what, and what happens
   instead. "A new contributor on Windows cannot run the test suite: `bun test` fails on path
   separators" is a problem. "Test setup is bad" is a complaint.
2. Separate symptom from cause. Ask what the user saw — the error, the bad number, the slow
   screen — not what they concluded. A stack trace and one example input beat a diagnosis
   written in a sentence.
3. List the constraints and say where each comes from: existing dependencies, platforms that
   must keep working, deadline, data that cannot be touched, who reviews. Mark each hard or
   soft, and notice which ones the user never actually stated.
4. Write success criteria as things you could run or show: a test that fails today and should
   pass, a number that should move and by how much, a diff a reviewer should be able to read
   in one sitting. If you cannot check it, it is a wish, not a criterion.
5. Write the non-goals. What is deliberately out of scope this time? Non-goals protect the
   work from growing and give you an honest answer when the scope creeps later.
6. If a remaining ambiguity changes the shape of the work, ask now — give the two readings
   and what each implies. Do not ask about details you can safely decide yourself.
7. Read the framing back in the output shape below and get a nod before moving on.

## Output

Use this shape, short enough to read in a minute:

```markdown
## Problem
<one observable sentence>

## Evidence
- <what the user saw: error, number, screenshot description>
- <example input / command that reproduces it>

## Constraints
- hard: <constraint> — <source>
- soft: <constraint> — <source>

## Success criteria
- [ ] <checkable statement>

## Non-goals
- <what this does not cover>
```

## Pitfalls

- Turning the framing into the design. If you catch yourself naming classes, tables or
  libraries, that is the next skill (`idea-diverge`), not this one.
- Restating the user's words as the problem. "Make search faster" is the request; the problem
  is "searching 40 results takes 6 seconds on a phone".
- Success criteria that need a human to judge. "Feels cleaner" cannot be checked by anyone
  but the author.
- Silently dropping a constraint the user cares about because it was inconvenient. Write it
  down and mark it hard; let the user decide to relax it.

Next in the pipeline: `skills/idea-diverge`.
