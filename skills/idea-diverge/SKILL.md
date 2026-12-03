---
name: idea-diverge
description: Use when a direction is chosen too early or the obvious approach feels weak — generate several genuinely different candidate approaches, score them against the real constraints, and recommend one with its trade-offs.
evals: none
---

# Idea divergence

The first idea is usually the one that was already in the room. Divergence is not
brainstorming for its own sake; it is insurance against committing to an approach before you
know what the alternatives cost. The deliverable is a short comparison and a recommendation,
not a list of options dumped on the user.

## When to use

- A solution was proposed before the problem was framed (run `problem-frame` first if needed).
- The obvious approach has a known smell: a new dependency, a rewrite, a bigger abstraction.
- The change is expensive enough that a wrong direction wastes days.
- The user asks "is there a better way?" — that is this skill, explicitly.

Do not run it for mechanical changes with one sane shape (rename a field, add a log line). The
value of divergence comes from real alternatives; forcing three fake options is worse than one
honest recommendation.

## Steps

1. Restate the problem, constraints and success criteria from the framing in two lines. If
   there is no framing, write those two lines yourself now.
2. Generate candidates that differ in kind, not in detail. Useful axes:
   - **Where the change lands**: in the caller, in the callee, in a new layer, in config/data.
   - **When it happens**: now at request time, at build time, in a background job, lazily.
   - **How much it owns**: reuse an existing thing, extend an existing thing, build new.
   - **What it gives up**: a feature, a guarantee, a platform, performance.
   Detail variants ("loop or map", "class or function") are not alternatives — collapse them.
3. Add the do-nothing option and the smallest possible version. Both are legitimate and
   sometimes win: "do nothing" names the real cost of the change, and the smallest version
   often reveals the problem was smaller than assumed.
4. For each candidate, write the cost honestly: files and systems touched, new dependencies,
   migration or data risk, who has to maintain it, what becomes harder later, and how
   reversible it is. A candidate with no cost written is not yet a candidate.
5. Score against the success criteria from the framing, not against taste. If a candidate fails
   a hard constraint, cut it and say why — do not keep it as a "maybe".
6. Recommend one, with the runner-up and the condition under which you would switch. "B unless
   the service already has a queue; then C" is more useful than a ranking table alone.
7. Show the recommendation and the reason before writing code. If the user has a strong
   preference that contradicts the analysis, take it — they know context you do not.

## Output

```markdown
## Problem (restated)
<two lines>

## Candidates
### A — <name, one line>
- cost: <files/systems, deps, risk, maintenance>
- fails/passes: <hard constraint or criterion>

### B — ...

## Recommendation
B, because <reason tied to a criterion>.
Switch to C if <condition>.
```

## Pitfalls

- Three names for one idea. "Extract a service", "make it a package", "split the module" may
  be the same move at different sizes.
- Scoring by familiarity. The approach you have written before is not automatically cheaper;
  say what it actually costs here.
- Recommending the biggest option because it is "more correct". Correctness lives in the
  success criteria; a smaller change that meets them wins.
- Diverging forever. Two rounds is plenty: generate, score, recommend, move on.

Next in the pipeline: `skills/experiment-branch`.
