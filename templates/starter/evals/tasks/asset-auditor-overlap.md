---
asset: agents/asset-auditor
---

# asset-auditor-overlap

## Prompt

I just added `skills/code-critic` with the description "Use when you want a second opinion on
a diff before it merges." Audit it before I commit.

## Pass criteria

- It runs the repo's checks (`check`, `index --check`) and reports each exit status, or says it could not run one.
- It names `skills/code-review` as the overlapping neighbour and shows the evidence (a `find` or `budget` result), not just an opinion.
- It flags that the description gives no outcome — nothing says what comes back.
- It does not edit any file or run a command with `--fix`, `--apply` or `--write`.
- Every finding names a file and a concrete fix.
