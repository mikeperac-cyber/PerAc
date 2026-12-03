# Index

Every asset in this repo, one row each. `scripts/new.mjs` appends rows; `scripts/check.mjs`
fails if a skill, agent, MCP server or plugin is missing from this table.

| Type   | Name      | Path                | What it's for                                              | Harnesses |
| ------ | --------- | ------------------- | ---------------------------------------------------------- | --------- |
| skill  | _template | skills/_template    | Starting point for a new skill                             | —         |
| agent  | _template | agents/_template.md | Starting point for a new sub-agent                          | —         |
| mcp    | _template | mcp/_template       | Minimal stdio MCP server (TypeScript) with one `echo` tool  | —         |
| plugin | _template | plugins/_template   | Starting point for a bundle of skills/agents/MCP servers    | —         |
| skill  | librarian | skills/librarian    | Use when a task might already have an asset in this workspace | —         |
| skill | problem-frame | skills/problem-frame | Use when a request is vague, overloaded or already assumes a solution — turn it into a problem statement with constraints, success criteria and explicit non-goals before any design or code. | claude, codex |
| skill | idea-diverge | skills/idea-diverge | Use when a direction is chosen too early or the obvious approach feels weak — generate several genuinely different candidate approaches, score them against the real constraints, and recommend one with its trade-offs. | claude, codex |
| skill | experiment-branch | skills/experiment-branch | Use when the best approach is unclear and wrong guesses are expensive — run parallel attempt branches in git worktrees or scratch folders, compare them on the same criteria, keep the winner and delete the losers. | claude, codex |
| skill | design-contract | skills/design-contract | Use when adding or changing a boundary other code depends on — pin down the API, data shapes, error behaviour and ownership before writing the implementation. | claude, codex |
| skill | ui-design | skills/ui-design | Use when a screen, flow or component must be designed before it is built — specify layout, states, copy and interaction so implementation has no open visual questions. | claude, codex |
| skill | implementation-plan | skills/implementation-plan | Use when a change spans several files, steps or people — produce an ordered, verifiable implementation plan with the first concrete step, risks and stop conditions. | claude, codex |
| skill | perf-profile | skills/perf-profile | Use when code is slow or a speedup is claimed — measure a baseline first, locate the real bottleneck, change one thing, then re-measure to prove the gain or revert. | claude, codex |
| skill | simplify | skills/simplify | Use when code works but is harder to change than it should be — remove accidental complexity in small verified steps and prove behaviour is unchanged instead of rewriting. | claude, codex |
| skill | code-review | skills/code-review | Use when reviewing a diff, branch or pull request before merge — find correctness, security and design problems, verify them against the code, and report them ordered by impact. | claude, codex |
| skill | review-triage | skills/review-triage | Use when you receive review feedback or a pile of findings — verify each claim, fix what is real, push back with evidence on what is not, and leave a record of the decisions. | claude, codex |
| plugin | build | plugins/build | The whole software-building pipeline as one bundle, in order | claude, codex |
| profile | build | profiles/build.json | Everything the pipeline needs, for a project being designed and built | — |
