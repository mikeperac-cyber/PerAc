---
name: simplify
description: Use when code works but is harder to change than it should be — remove accidental complexity in small verified steps and prove behaviour is unchanged instead of rewriting.
evals: none
---

# Simplify

Simplicity is not fewer lines. It is fewer things a reader has to hold in their head to
change the code safely. That means removing accidental complexity — layers that exist for no
reason, options nobody uses, duplication that has drifted — while proving the behaviour
stayed the same. A rewrite is not simplification; it is a new risk with the same name.

## When to use

- You are about to change a file and it takes a long time to understand.
- The same logic appears in two or three places with small differences.
- A function has flags or parameters that every caller passes the same way.
- An abstraction has one implementation and one caller.
- A change required touching five files for what should be a local edit.

Do not simplify for taste alone: formatting, naming style and personal preference are not
accidental complexity. Skip it when the code is already easy to change and the work at hand
is small — the risk of the change outweighs the gain.

## Steps

1. Establish the safety net before touching anything: the tests that cover this code pass, and
   you know which behaviour they do not cover. If coverage is thin, write a characterisation
   test around the current behaviour first — it will feel odd to encode behaviour you suspect
   is wrong, but it is what proves the change later.
2. Pick one target and name it precisely: "the `retry` flag on `fetchPage` is always true",
   "these two functions differ only by the log prefix". Vague targets become open-ended work.
3. Choose the smallest form of the change, in this order of preference:
   - inline an abstraction that has one caller
   - collapse a flag or parameter that always has the same value
   - delete dead code and unused exports
   - merge duplicated logic that is genuinely the same
   - move code closer to where it is used
   Only extract or add an abstraction when the duplication is real and stable — premature
   extraction is how code becomes hard to change.
4. Apply the change in one reviewable step. If the diff is large, split it; each step keeps
   the tests green.
5. Run the tests and the typecheck. For behaviour the tests do not cover, compare the old and
   new paths by hand on one concrete input, or with a quick before/after script.
6. Look for what the change revealed: a caller now identical to another, a parameter now
   unused, a file now tiny. Remove those too, in separate steps.
7. Stop when the next candidate would change behaviour or when the remaining complexity is
   essential. Not every abstraction is accidental; some exist for reasons you cannot see.

## Output

```markdown
## Target
<the specific accidental complexity>

## Change
<what was removed or inlined>

## Proof
- tests: `<command>` — pass
- behaviour: <how you checked what tests do not cover>

## Left alone
- <complexity that turned out to be essential, and why>
```

## Pitfalls

- Rewriting instead of simplifying. A rewrite changes behaviour, breaks callers and cannot be
  reviewed as a simplification.
- Refactoring without a safety net. If no test covers the behaviour and you cannot characterise
  it, the change is unverifiable.
- Deleting "unused" code that is used through reflection, config, an entry point or another
  package. Check the consumers before deleting.
- Adding an abstraction while claiming to simplify. Extraction is the opposite move; make it a
  separate, justified change.
- A giant simplification branch. Many small reviewed steps beat one large unreviewable diff.

Next in the pipeline: `skills/code-review`.
