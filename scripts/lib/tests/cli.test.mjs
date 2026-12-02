import test from "node:test";
import assert from "node:assert/strict";
import { parse, usageText, UsageError } from "../cli.mjs";

const spec = {
  name: "scripts/demo.mjs",
  flags: ["apply"],
  options: { dest: { label: "<path>", default: null }, days: "0" },
  names: ["command", "target"],
  min: 1,
  max: 2,
};

test("reads boolean flags, option values and positionals", () => {
  const { flags, options, positionals } = parse(["--apply", "--dest", "out", "diff", "claude"], spec);
  assert.equal(flags.apply, true);
  assert.equal(options.dest, "out");
  assert.deepEqual(positionals, ["diff", "claude"]);
});

test("accepts --option=value", () => {
  const { options } = parse(["--dest=out", "diff"], spec);
  assert.equal(options.dest, "out");
});

test("a following flag is never an option value", () => {
  assert.throws(() => parse(["--dest", "--apply", "diff"], spec), (error) => {
    assert.ok(error instanceof UsageError);
    assert.match(error.message, /--dest needs a value/);
    return true;
  });
});

test("rejects an unknown flag instead of ignoring it", () => {
  assert.throws(() => parse(["--nope", "diff"], spec), /unknown flag --nope/);
});

test("rejects a value on a boolean flag", () => {
  assert.throws(() => parse(["--apply=yes", "diff"], spec), /does not take a value/);
});

test("enforces positional bounds", () => {
  assert.throws(() => parse([], spec), /missing <command>/);
  assert.throws(() => parse(["a", "b", "c"], spec), /unexpected argument "c"/);
});

test("variadic keeps the extra positionals", () => {
  const { positionals } = parse(["a", "b", "c"], { ...spec, variadic: true, min: 0 });
  assert.deepEqual(positionals, ["a", "b", "c"]);
});

test("--help is reported, not treated as a positional", () => {
  assert.equal(parse(["--help"], spec).help, true);
});

test("options keep their declared defaults", () => {
  const { options } = parse(["diff"], spec);
  assert.equal(options.days, "0");
  assert.equal(options.dest, null);
});

test("usage text names options, flags and required positionals", () => {
  const text = usageText(spec);
  assert.match(text, /--dest <path>/);
  assert.match(text, /--apply/);
  assert.match(text, /<command>/);
});
