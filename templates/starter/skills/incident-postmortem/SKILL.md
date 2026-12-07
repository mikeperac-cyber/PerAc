---
name: incident-postmortem
description: Use when an outage or production incident has been mitigated — reconstruct the timeline, separate proximate triggers from systemic causes, and define verifiable prevention actions.
evals: none
---

# Incident Postmortem

An incident already cost uptime, user trust, or data; wasting the pain on vague pledges ("be more careful") guarantees a repeat. A blameless postmortem reconstructs what the system actually did, separates the immediate trigger from the missing safeguards that allowed it, and commits to concrete, verifiable engineering changes.

## When to use

- After a production outage, sev-1/sev-2 incident, bad deploy, or data-integrity scare has been stabilized and mitigated.
- After a significant near-miss where only luck prevented user impact.

Do not use this while an incident is still actively breaking production (`skills/debug-reproduce` to isolate and mitigate first).

## Process

1. Confirm the incident is mitigated and state the user-visible impact in concrete numbers: start/end timestamps (UTC), duration, affected endpoints or cohorts, error rate, and any data loss or manual recovery needed.
2. Reconstruct a factual, timestamped UTC timeline from logs, deploy history, alerts, and incident chat:
   - `T_inject`: when the latent flaw or trigger entered production.
   - `T_impact`: when user-visible degradation started.
   - `T_detect`: when automated monitoring or a human first noticed.
   - `T_mitigate`: when service returned to healthy SLO.
3. Separate the **proximate trigger** (e.g., "a config push enabled flag X") from **systemic root causes** (e.g., "flag validation ran only client-side, rollout lacked canary abort, and alert threshold required 30 minutes of 5xxs"). Ask "why did the system allow this failure to reach users?" rather than "who ran the command?".
4. Audit detection and response gaps explicitly: compute Time to Detect (`TTD`) and Time to Mitigate (`TTM`), inspect why existing alerts or runbooks did or did not help, and note what went well so teams keep effective safeguards.
5. Define prioritized prevention actions partitioned into three classes — **Prevent** (make the failure class impossible or caught pre-merge), **Detect** (cut TTD via alerts/canaries), and **Mitigate** (cut TTM via kill switches, automated rollbacks, runbooks). Every action needs a single owner, priority, and observable completion check.

## Rules

- Stay strictly blameless: never name individuals as causes or write "human error" as a root cause — human mistakes are triggers that systems must tolerate safely.
- Separate observed facts (logs, metrics, commits) from hypotheses; label unconfirmed hypotheses clearly.
- Reject non-actionable follow-ups ("add better tests", "communicate more"); specify the exact check, alert, or guard to build.

## Output

```markdown
# Incident Postmortem: <Short Title>

- Severity: <Sev-1/2/3> | Impact window: <UTC start - end> (<duration>)
- User impact: <quantified blast radius>
- TTD: <time> | TTM: <time>

## Timeline (UTC)
- HH:MM — <event backed by log/commit/alert>

## Root Cause Analysis
- Proximate trigger: <immediate event>
- Systemic causes:
  1. <missing guard / design gap>
  2. <detection or blast-radius gap>

## What Worked / What Delayed Recovery
- Worked: <...>
- Gaps: <...>

## Action Items
| Class | Priority | Action | Owner | Verifiable Done Check |
| --- | --- | --- | --- | --- |
```
