---
name: ui-design
description: Use when a screen, flow or component must be designed before it is built — specify layout, states, copy and interaction so implementation has no open visual questions.
evals: none
---

# UI design

A screen is a set of states, not a picture. Most "design" rework is not taste: it is states
that were never designed — empty, loading, error, too long, too narrow, keyboard-only — and
discovered by the person implementing them, at the worst time. Designing before building means
answering those questions on paper, where they cost minutes.

## When to use

- A new screen, page, panel, dialog, form or flow.
- A restyle or redesign where the structure is also changing.
- A component that will be reused in several contexts (list item, card, table cell).
- The user gives a reference ("like Linear", a screenshot, a brand guide) and expects a
  faithful result.

Skip it when the design already exists in the codebase and you are copying an established
pattern — reuse the pattern, do not redesign it. Skip it for changes with no visual decision
in them (a copy fix, a colour token swap).

## Steps

1. State the job of the screen in one line: who is here, what they are trying to finish, and
   what happens on success. If you cannot state it, the design has no target.
2. List the content in priority order — what must be visible at a glance, what is secondary,
   what can be one click away. Layout follows priority; decide priority before layout.
3. Lay out the structure: the regions on the screen and their relative sizes, in a rough
   sketch (ASCII boxes or a short list) rather than a polished mockup. Note what is fixed and
   what flexes at narrow widths.
4. Design the states, one by one, before the happy path is finished:
   - loading (skeleton, spinner, or optimistic — and which)
   - empty (first run, no results, permission denied — with copy)
   - error (what failed, what the user can do, retry or not)
   - partial (some data loaded, stale data, capped lists, "show more")
   - long and short content (a 200-character name, a table with one row)
   - narrow (a phone-sized column) and keyboard-only
5. Write the copy as real strings, not placeholders: titles, button labels, empty states,
   error messages. Real copy exposes layout problems that lorem ipsum hides.
6. Specify interaction: what each control does, focus order, what is disabled and why, what
   confirms a destructive action, and how a user gets out of a dialog.
7. Choose the visual direction in tokens, not adjectives: type scale, spacing rhythm, colour
   roles, radius and density. Use the project's existing tokens where they exist.
8. Check the design against the constraints from `problem-frame`: data that may be missing,
   permissions, performance of long lists, i18n string length, accessibility contrast.
9. Show the design (sketch + state table + copy) before implementing. Name the questions you
   decided and the ones you need the user to settle.

## Output

```markdown
## Job
<who, what, success>

## Structure
<regions + priority order>

## States
| state | shows | user can |
| --- | --- | --- |

## Copy
- title: <real string>
- empty: <real string>
- error: <real string>

## Interaction
- <control> → <effect>; focus order <…>; escape <…>

## Tokens
<type, spacing, colour roles, radius, density>
```

## Pitfalls

- Designing only the happy path with perfect data. Empty and error are the states users
  actually hit.
- Placeholder copy. "Lorem ipsum" and "Button" hide the layout problems real strings create.
- A hero mockup with no narrow version. Most traffic is narrow.
- Choosing visual direction by adjectives. "Modern and clean" is not a decision; tokens are.
- Ignoring what already exists. Reusing the project's components and tokens beats inventing a
  second visual language.

Next in the pipeline: `skills/implementation-plan`.
