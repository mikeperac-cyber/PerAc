# Routing cases

One line per case: a prompt a person would plausibly type, and the asset that should be
chosen for it. A harness picks from the catalogue descriptions alone, so these test the
descriptions, not the skills. Validate them with `perac route --check` and run them with
`perac route` (offline) or `perac route --model <name>`.

- Can you look over my branch before I merge it and tell me what is wrong with it -> skills/code-review
- Go through this pull request and flag any security or correctness problems -> skills/code-review
- The checkout test started failing this morning and I do not know why -> skills/debug-reproduce
- It crashes sometimes but I cannot make it happen every time -> skills/debug-reproduce
- Before I write the handler, decide what the endpoint accepts, returns and how it fails -> skills/design-contract
- We are adding a shared data format other teams will depend on -> skills/design-contract
- I am not sure which of these two designs is better and trying the wrong one is expensive -> skills/experiment-branch
- Try both implementations side by side in separate worktrees and keep whichever wins -> skills/experiment-branch
- We settled on the first idea but it feels weak, what else could we do -> skills/idea-diverge
- Give me several really different ways to approach this and recommend one -> skills/idea-diverge
- This change touches a dozen files, lay out the order to do it in -> skills/implementation-plan
- Write me a step by step plan with the risks before we start building -> skills/implementation-plan
- Is there already a skill or agent in the workspace for doing this -> skills/librarian
- Find the right asset before I improvise this procedure myself -> skills/librarian
- The report page takes ten seconds to load, find out why -> skills/perf-profile
- Someone says this rewrite is twice as fast, prove it with measurements -> skills/perf-profile
- The request is vague and already assumes we need a new database, what is the real problem -> skills/problem-frame
- Turn this fuzzy ask into a problem statement with success criteria and non-goals -> skills/problem-frame
- Draft the release notes for everything merged since the last tag -> skills/release-notes
- Write the changelog for users with breaking changes and upgrade steps -> skills/release-notes
- A reviewer left twenty comments on my pull request, work out which are right -> skills/review-triage
- Sort through this list of findings, fix the real ones and push back on the rest -> skills/review-triage
- The code works but it is tangled and hard to change, clean it up safely -> skills/simplify
- Remove the needless complexity here without changing what it does -> skills/simplify
- Design the settings screen with its states and copy before anyone builds it -> skills/ui-design
- Specify the layout and interactions for the onboarding flow -> skills/ui-design
