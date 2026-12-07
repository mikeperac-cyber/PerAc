---
name: release-notes
description: Use when shipping a change that needs user-facing release notes — turn merged commits and diffs into grouped notes with highlights, breaking changes and upgrade steps.
evals: none
---

# Release notes

Good release notes tell users what changed for them, not what changed in the repo.
Their job is to answer three questions: should I upgrade, what will I notice, and
what must I do differently. A dump of commit titles answers none of them.

## When to use

- A change is about to ship: a tag, a version bump, a merge to main that gets released.
- A pull request needs a user-facing summary for the changelog.
- Someone asks "what's in this release" or "write the notes for vX.Y.Z".

Do not use this for the internal record of what happened (the git log already does
that), for a marketing announcement, or for a single typo fix that needs no notes.

## Steps

1. Establish the range first: the previous tag to `HEAD` (`git tag --sort=-v:refname`,
   then `git log <prev>..HEAD --oneline`), or the merged branch against its base.
   Agree the range before writing a word — notes for the wrong range are wrong notes.
2. Collect the raw material: commit titles, merged PR titles, and `git diff --stat`
   for the range. Group obviously related commits (a fix and its follow-up) into one
   entry now, so the notes do not list the same change twice.
3. Classify each entry by user impact, not by file changed:
   - highlight: the 1–3 changes a user would upgrade for
   - feature: new behaviour a user can use
   - fix: behaviour that was wrong and is now right
   - breaking: anything that forces the user to change something
   - internal: refactors, tooling, tests — leave these out of the notes
4. Write one line per entry in the user's language: what they can do now, or what
   stops going wrong. Name the area (`auth`, `CLI`, `API`) when it disambiguates.
   Drop hashes, branch names and reviewer names — they belong in the log, not here.
5. Call out every breaking change with what breaks and the upgrade step, in this order:
   what changed, who is affected, the smallest migration. A breaking change with no
   migration step is an unfinished note.
6. Verify each line traces to the range: the commit, PR or diff hunk behind it.
   A line you cannot trace is invented — delete it or find its source. Check the diff
   for user-visible changes the commit titles hide (flags, defaults, error text).
7. Keep it short enough to scan: highlights first, then groups, then the full list.
   If everything is a highlight, nothing is.

## Output

```markdown
## Highlights
- <the 1–3 changes worth upgrading for>

## What's changed
### Features
- <area>: <what the user can do now>

### Fixes
- <area>: <what stops going wrong>

## Breaking changes
- <what changed> — affected: <who> — migrate: <smallest step>

## Notable internal
<only when an internal change affects contributors or self-hosters; otherwise omit>
```

## Pitfalls

- Dumping the raw commit log. Commit titles describe the author's work, not the
  user's change — translating them is the job.
- One entry per commit. A fix plus its follow-up is one change, not two.
- Missing the quiet breaking change: a renamed flag, a changed default, an error
  shape the client parses. Read the diff, not just the titles.
- Internal detail in user notes: file paths, refactors, dependency bumps nobody
  consumes directly. Leave them out unless they force action.
- Guessing impact. When you cannot tell whether a change is user-visible, say so
  instead of promoting it to a highlight.
