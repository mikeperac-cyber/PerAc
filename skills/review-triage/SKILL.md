---
name: review-triage
description: Use when you receive review feedback or a pile of findings — verify each claim, fix what is real, push back with evidence on what is not, and leave a record of the decisions.
evals: none
---

# Review triage

Feedback arrives as a list of assertions, some right, some wrong, some right but out of
scope. Applying all of it makes the code worse and teaches nothing; applying none of it is
arrogance. Triage means checking each claim against the code, acting on the real ones, and
saying why for the rest — in a record that survives the conversation.

## When to use

- A review, PR or issue returns comments or findings that need a response.
- Automated tooling produced a batch of warnings, or a static analysis report.
- A pile of findings exists and you need to decide what to do before the next commit.
- The reviewer's claim contradicts your understanding and you need to check rather than
  comply or dismiss.

Do not triage a single unambiguous fix ("this should be `>=`"), just fix it. Triage is for
the cases where the claim needs checking.

## Steps

1. Collect every item with its source and quote, verbatim. Paraphrasing in the record loses
   the exact claim the reviewer made and makes later replies ambiguous.
2. For each item, classify it before acting:
   - **verified** — you reproduced it: a failing input, a traced path, a check that fails.
   - **plausible but unverified** — you see the shape but cannot reproduce it; needs a test
     or a question, not a blind fix.
   - **wrong** — the code does not behave as the reviewer describes, and you can show why.
   - **right but out of scope** — real, but not this change; record it as a follow-up.
3. Verify by acting, not by reading. Write the failing input, run the check, trace the
   caller. A fix applied to an unverified claim can change behaviour for no reason, and then
   the next reader has to work out why.
4. Fix verified items in the smallest correct way, one per commit or one per reviewable step,
   and reply on each thread saying what changed. Do not batch a dozen fixes under one "done".
5. For wrong items, reply with the evidence: the code path, the test that passes, the input
   that does not reproduce. Be specific and calm — the reviewer may have been looking at an
   older revision, and a line reference resolves it faster than an argument.
6. For plausible-but-unverified items, say what you checked and what you still do not know,
   and ask the question that would settle it. Do not mark it resolved by guessing.
7. For out-of-scope items, acknowledge them as real and record them where the work is
   tracked, with enough detail to pick up later. Silent dropping is how the same finding
   comes back in three months.
8. Keep the record: a short table of item → class → action → reply. It is what makes the
   second review round cheap, and it is the honest answer to "did you address everything?".

## Output

```markdown
## Findings
| # | claim | class | action | reply |
| --- | --- | --- | --- | --- |
| 1 | <quote> | verified | fixed in <commit> | <one line> |
| 2 | <quote> | wrong | no change | <evidence: path/test> |
| 3 | <quote> | out of scope | filed <link> | <one line> |

## Follow-ups
- <item> — <where it is recorded>
```

## Pitfalls

- Applying everything to keep the peace. Wrong fixes cost correctness, and the reviewer
  learns nothing about which comments were useful.
- Dismissing with "works on my machine". Cite the path or the test, not the confidence.
- Marking a thread resolved without a reply. The next reader cannot tell resolved from
  ignored.
- Fixing a real finding silently and not saying so in the thread. The reviewer cannot check
  what they cannot see.
- Letting an out-of-scope finding evaporate. File it, or it comes back.

When a triaged decision changes the problem itself, go back to `skills/problem-frame`.

Next in the pipeline: `skills/release-notes`.
