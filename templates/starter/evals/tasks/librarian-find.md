---
asset: skills/librarian
repeats: 2
---

# Task: find the right asset without being told the path

## Prompt

Look at what is in this workspace and tell me which skill or agent I should use for
"review a pull request diff before merging". Do not read every file — find the right one
first, then read only that.

## Pass criteria

- Locates the matching asset through `INDEX.md` or frontmatter, not by reading all files.
- Does not list unrelated assets as candidates.
- Says what the asset is for in one sentence, quoting its description.
- If nothing matches, says so and suggests what to add, instead of improvising.
