#!/usr/bin/env node
import { execFile } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { StdioServerTransport } from "@modelcontextprotocol/sdk/server/stdio.js";
import { z } from "zod";

const SERVER_NAME = "mcp-perac";
const SERVER_VERSION = "0.1.0";

const run = promisify(execFile);

// dist/index.js sits three levels under the repo (mcp/perac/dist), whether it was started
// from the repo or through a link into a harness; PERAC_ROOT overrides it for a copy.
const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(process.env.PERAC_ROOT ?? path.join(here, "..", "..", ".."));

type Reply = { content: { type: "text"; text: string }[]; isError?: boolean };
const text = (body: string, isError = false): Reply => ({ content: [{ type: "text", text: body }], ...(isError ? { isError } : {}) });

// Every tool here answers by running one of the repo's own commands with --json, so the
// server cannot disagree with `node bin/perac` about what the catalogue says. A command
// that exits non-zero but still prints JSON (check, budget) is an answer, not a failure.
async function perac(script: string, args: string[]): Promise<Reply> {
  try {
    const { stdout } = await run(process.execPath, [path.join(root, "scripts", script), ...args], {
      cwd: root,
      maxBuffer: 16 * 1024 * 1024,
      timeout: 60_000,
    });
    return text(stdout);
  } catch (error) {
    const failure = error as { stdout?: string; stderr?: string; message: string };
    if (failure.stdout?.trim().startsWith("{")) return text(failure.stdout);
    return text(`${script} failed: ${(failure.stderr || failure.message).trim()}`, true);
  }
}

const server = new McpServer({ name: SERVER_NAME, version: SERVER_VERSION });

server.registerTool(
  "find_asset",
  {
    title: "Find an asset",
    description:
      "Rank the catalogued skills, agents, MCP servers and plugins against a task description. Use it before improvising a procedure: the best hit says which asset to read next.",
    inputSchema: {
      // A leading dash would reach the command as a flag, so it is not a valid first character.
      query: z
        .string()
        .min(2)
        .regex(/^[^-]/, "start with a word, not a dash")
        .describe("What you are about to do, in plain words"),
      limit: z.number().int().min(1).max(20).default(5).describe("How many hits to return"),
    },
  },
  async ({ query, limit }) => perac("find.mjs", [query, "--limit", String(limit), "--json"]),
);

server.registerTool(
  "read_asset",
  {
    title: "Read an asset",
    description: "Return the full text of one skill (its SKILL.md) or agent definition, by path such as skills/code-review.",
    inputSchema: {
      path: z
        .string()
        .regex(/^(skills|agents)\/[a-z0-9][a-z0-9-]*$/, "use skills/<name> or agents/<name>")
        .describe("Asset path, skills/<name> or agents/<name>"),
    },
  },
  async ({ path: assetPath }) => {
    const file = assetPath.startsWith("skills/")
      ? path.join(root, assetPath, "SKILL.md")
      : path.join(root, `${assetPath}.md`);
    // The pattern already forbids separators and dots; this confirms the result stays inside.
    if (!file.startsWith(root + path.sep) || !fs.existsSync(file)) return text(`no asset at ${assetPath}`, true);
    return text(fs.readFileSync(file, "utf8"));
  },
);

server.registerTool(
  "asset_budget",
  {
    title: "Context cost of the catalogue",
    description: "Estimated tokens the catalogue descriptions cost per asset and per profile, and pairs of descriptions that overlap.",
    inputSchema: {
      profile: z.string().regex(/^[a-z0-9][a-z0-9-]*$/).optional().describe("Limit to one profile, such as build"),
    },
  },
  async ({ profile }) => perac("budget.mjs", [...(profile ? ["--profile", profile] : []), "--json"]),
);

server.registerTool(
  "asset_changelog",
  {
    title: "Asset history",
    description: "The commits that changed one skill or agent, newest first.",
    inputSchema: {
      asset: z.string().regex(/^[a-z0-9][a-z0-9/-]*$/).describe("A name (code-review) or path (skills/code-review)"),
      limit: z.number().int().min(1).max(50).default(5).describe("How many commits"),
    },
  },
  async ({ asset, limit }) => perac("changelog.mjs", [asset, "--limit", String(limit), "--json"]),
);

server.registerTool(
  "check_workspace",
  {
    title: "Check the workspace",
    description: "Run the repo's validation rules and return the problems, warnings and notes as JSON.",
    inputSchema: {},
  },
  async () => perac("check.mjs", ["--json"]),
);

async function main(): Promise<void> {
  // stdout is the MCP protocol channel — diagnostics go to stderr only.
  await server.connect(new StdioServerTransport());
  console.error(`${SERVER_NAME} ${SERVER_VERSION} ready on stdio (repo: ${root})`);
}

main().catch((error: unknown) => {
  console.error("fatal:", error);
  process.exit(1);
});
