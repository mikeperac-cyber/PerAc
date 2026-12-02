// One argument parser for every script here.
//
// Before this module each script carried its own `value(flag, fallback)` and `fail()`,
// so conventions drifted: booleans were read with `includes`, options with an index
// lookup (which silently swallowed `--dest --apply` as the value "--apply"), and no
// script rejected an unknown flag. Declaring a spec next to the script keeps the
// surface readable while the parsing itself exists once.

export class UsageError extends Error {}

const isLongFlag = (token) => typeof token === "string" && token.startsWith("--") && token.length > 2;

const labelOf = (option) => {
  if (option && typeof option === "object") return option.label ?? "<value>";
  return "<value>";
};

const defaultOf = (option) => (option && typeof option === "object" ? option.default : option);

/**
 * Parse argv against a declarative spec.
 *
 * spec = {
 *   name: "scripts/link.mjs",                  // used in usage text
 *   summary: "Link assets into a harness.",     // optional one-liner
 *   flags: ["apply", "force"],                  // booleans, default false
 *   options: { dest: { label: "<path>" } },     // value flags; object form may carry a default
 *   names: ["command", "target"],               // positional labels
 *   min: 1, max: 2,                             // positional bounds
 *   variadic: false,                            // true: extra positionals stay in `positionals`
 * }
 */
export function parse(argv, spec = {}) {
  const flagNames = spec.flags ?? [];
  const optionSpec = spec.options ?? {};
  const names = spec.names ?? [];
  const max = spec.variadic ? Infinity : spec.max ?? names.length;
  const min = spec.min ?? 0;

  const flags = Object.fromEntries(flagNames.map((name) => [name, false]));
  const options = {};
  for (const [name, definition] of Object.entries(optionSpec)) {
    options[name] = defaultOf(definition);
  }

  const positionals = [];
  let help = false;

  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];

    if (token === "--help" || token === "-h") {
      help = true;
      continue;
    }
    if (!isLongFlag(token)) {
      positionals.push(token);
      continue;
    }

    const equals = token.indexOf("=");
    const name = token.slice(2, equals === -1 ? undefined : equals);
    const inline = equals === -1 ? undefined : token.slice(equals + 1);

    if (Object.hasOwn(flags, name)) {
      if (inline !== undefined) throw new UsageError(`--${name} does not take a value`);
      flags[name] = true;
      continue;
    }

    if (Object.hasOwn(options, name)) {
      let next = inline;
      if (next === undefined) {
        const candidate = argv[i + 1];
        // A following flag is never the value: `--dest --apply` is a mistake, not a path.
        if (candidate === undefined || isLongFlag(candidate)) {
          throw new UsageError(`--${name} needs a value${labelOf(optionSpec[name]) !== "<value>" ? ` ${labelOf(optionSpec[name])}` : ""}`);
        }
        next = candidate;
        i += 1;
      }
      options[name] = next;
      continue;
    }

    throw new UsageError(`unknown flag --${name}`);
  }

  // --help explains the command; it never fails for a missing argument.
  if (help) return { flags, options, positionals, help };

  if (positionals.length > max) {
    throw new UsageError(`unexpected argument "${positionals[max]}"`);
  }
  if (positionals.length < min) {
    const missing = names.slice(positionals.length, min).map((name) => `<${name}>`);
    throw new UsageError(`missing ${missing.join(" ")}`);
  }

  return { flags, options, positionals, help };
}

export function usageText(spec = {}) {
  const parts = [`node ${spec.name ?? "script"}`];
  for (const [name, definition] of Object.entries(spec.options ?? {})) {
    parts.push(`[--${name} ${labelOf(definition)}]`);
  }
  for (const flag of spec.flags ?? []) parts.push(`[--${flag}]`);
  (spec.names ?? []).forEach((name, index) => {
    if (spec.variadic && index === (spec.names ?? []).length - 1) parts.push(`[<${name}>...]`);
    else if (index < (spec.min ?? 0)) parts.push(`<${name}>`);
    else parts.push(`[<${name}>]`);
  });
  const lines = [`usage: ${parts.join(" ")}`];
  if (spec.summary) lines.push("", spec.summary);
  lines.push("", "Options: --help");
  return lines.join("\n");
}

/** Parse or exit: one error format, one exit code, for every command. */
export function parseOrExit(argv, spec = {}) {
  try {
    const parsed = parse(argv, spec);
    if (parsed.help) {
      console.log(usageText(spec));
      process.exit(0);
    }
    return parsed;
  } catch (error) {
    if (!(error instanceof UsageError)) throw error;
    console.error(`error: ${error.message}`);
    console.error(`\n${usageText(spec)}`);
    process.exit(1);
  }
}
