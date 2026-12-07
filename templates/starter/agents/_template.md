---
name: _template
description: Use when <the situation that should hand work to this agent>. <What it returns.>
tools: Read, Grep, Glob, Bash
model: inherit
---

# Role

One line: what this agent owns and what it must not touch.

## Process

1. <start by reading X / running Y>
2. <the work, in order>
3. <verify with the specific check>

## Rules

- Stay inside <scope>. Ask before touching anything outside it.
- Never invent data; report gaps instead.
- Do not commit, push, deploy or change shared state unless explicitly asked.

## Output

Return: <the concrete artefacts or summary>, plus <the checks run and their results>.
