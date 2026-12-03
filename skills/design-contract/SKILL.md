---
name: design-contract
description: Use when adding or changing a boundary other code depends on — pin down the API, data shapes, error behaviour and ownership before writing the implementation.
evals: none
---

# Design contract

Every boundary someone else codes against — an exported function, a module, an HTTP endpoint,
a database table, a message on a queue — is a promise. Writing the promise down before the
implementation does two things: it exposes design problems while they are cheap, and it lets
callers and implementation proceed in parallel without guessing.

## When to use

- New public surface: an endpoint, an exported module, a schema, a CLI command, an event.
- A change to existing surface that other code already depends on.
- Work split across people or sessions where both sides must agree before coding.
- A boundary you will not be able to change later without a migration.

Skip it for code that is private to one file and has one caller you are also editing. The
contract's value is proportional to how many places have to agree with it.

## Steps

1. Name the boundary and its owners: who calls it, who implements it, who owns the data
   behind it. If two teams own one table, that is a design problem to fix now.
2. Write the shape in the narrowest notation that is unambiguous — TypeScript types, a JSON
   example, a SQL `CREATE TABLE`, an OpenAPI snippet, a protobuf message. Choose real field
   names and real types, and include one filled-in example, not just the schema.
3. Decide what "absent" means everywhere: missing field vs `null` vs empty list vs `0`. This
   is where most boundary bugs live, and the answer must be one answer.
4. Write the error contract: what can fail, in what shape the failure arrives (error type,
   status code, error body), which failures are retryable, and what the caller is expected to
   do about each. "Throws on failure" is not a contract.
5. Decide versioning and change policy: is this additive-only, is a breaking change allowed,
   is there a deprecation window? If a field must never disappear, say so.
6. Check the contract against the constraints from `problem-frame`: does it need data the
   system does not have, a round trip that is too expensive, a permission that does not exist?
7. Write it down where callers will see it: the module's doc comment, the OpenAPI file, the
   schema file. A contract in a chat message is a contract nobody will find.
8. Get agreement from whoever will implement or consume it before building. If that is only
   you, state it in the plan as settled.

## Output

```markdown
## Boundary
<name> — callers: <who>, owner: <who>

## Shape
```ts
<types, with one filled example>
```

## Absent / empty
<one answer per field class>

## Errors
| failure | shape | retryable | caller should |
| --- | --- | --- | --- |

## Change policy
<additive-only / breaking allowed after X / deprecation window>
```

## Pitfalls

- Writing the shape after the code. Then the contract describes an accident instead of
  deciding one.
- Types with no example. A filled example catches ambiguity that types hide.
- An error contract that lists only expected failures. What happens on timeout, on partial
  write, on duplicate submission?
- A contract that quietly assumes the caller validates. Say who validates and what happens when
  they do not.
- Letting the implementation drift from the written contract without updating it. Then the
  contract becomes a lie that misleads the next reader.

Next in the pipeline: `skills/implementation-plan`.
