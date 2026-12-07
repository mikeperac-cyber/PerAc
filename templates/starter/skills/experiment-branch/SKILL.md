---
name: experiment-branch
description: Use when the best approach is unclear and wrong guesses are expensive — run parallel attempt branches in git worktrees or scratch folders, compare them on the same criteria, keep the winner and delete the losers.
evals: none
---

# Experiment branching

Some questions are cheaper to answer by building than by arguing. When two approaches each
look plausible and the cost of choosing wrong is a day of rework, build both small and let the
evidence decide. The discipline that makes this safe is that every branch is measured on the
same criteria and every loser is deleted.

## When to use

- Two or three approaches survive `idea-diverge` and the deciding factor is how they feel in
  real code: API ergonomics, migration pain, performance, diff size.
- The risk is in the unknown, not the known: a library behaves differently than documented,
  a schema change breaks more callers than expected.
- The work is valuable enough to justify two or three times the exploration cost.

Do not branch for reversible, one-file decisions — just make the call and move on. Branching
multiplies cost, and it only pays when uncertainty is real and expensive.

## Steps

1. Write the comparison criteria first, copied from the framing: the checks that decide the
   winner. Criteria written after the code exists become rationalisations.
2. Cap the number of branches. Two or three, never more. More branches mean less time on each
   and a weaker comparison.
3. Create one branch per attempt from the same base commit, in separate worktrees so you can
   switch without stashing:
   ```bash
   git worktree add ../wt-attempt-a -b attempt/a <base>
   git worktree add ../wt-attempt-b -b attempt/b <base>
   ```
   Scratch folders outside git are fine for throwaway spikes, but then the winner has to be
   reimplemented cleanly — account for that cost.
4. Implement each attempt to the same depth: enough to run the criteria, no more. A branch
   that stops at a sketch cannot be compared on performance or diff size.
5. Run the same criteria on every branch, with the same commands and inputs. Record the raw
   numbers and the diff sizes, not impressions. Where a criterion is qualitative, write one
   sentence per branch in the same words.
6. Pick the winner against the criteria. If the winner is not clear, say so and pick on the
   tiebreaker you wrote down in advance; a coin-flip with a written reason beats another
   round of branches.
7. Merge or rebase the winner onto the base. Delete the losing branches and their worktrees —
   stale attempts become confusing history and wasted disk:
   ```bash
   git worktree remove ../wt-attempt-b && git branch -D attempt/b
   ```
8. Report what was learned, including what the losers taught you that the winner does not
   contain. That knowledge is often the real value of the exercise.

## Output

```markdown
## Question
<the uncertainty being resolved>

## Criteria
- <measurable check>

## Results
| Criterion | A | B |
| --- | --- | --- |

## Winner
B — <reason>. Kept on `attempt/b`, merged into `<base>`.
## Deleted
attempt/a (learned: <one line>)
```

## Pitfalls

- Comparing on different bases or different inputs. Two attempts measured differently cannot
  be ranked.
- Letting one branch drift into scope the others do not have. Trim it or drop it.
- Keeping the losers "in case". If the winner is wrong later, rebuild — a stale branch is
  rarely the shortcut it looks like.
- Spiking in a scratch folder and shipping the spike. The winner still needs review and tests
  on the real branch.

Next in the pipeline: `skills/design-contract`.
