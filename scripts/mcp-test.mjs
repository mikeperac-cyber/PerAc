#!/usr/bin/env node
// Start each MCP server, complete the initialize/tools/list handshake, and report the
// tools it exposes. Optionally write a ready-to-use mcpServers block.
//
//   node scripts/mcp-test.mjs
//   node scripts/mcp-test.mjs notes
//   node scripts/mcp-test.mjs --write .mcp.json
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { root, readJson, mcps } from "./lib/workspace.mjs";
import { parseOrExit } from "./lib/cli.mjs";

const SPEC = {
  name: "scripts/mcp-test.mjs",
  summary: "Handshake every MCP server in mcp/ and report its tools.",
  options: {
    timeout: { label: "<ms>", default: "15000" },
    write: { label: "<file>" },
  },
  names: ["server"],
  variadic: true,
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const timeoutMs = Number(args.options.timeout);
const writeTo = args.options.write;
const requested = args.positionals;

const names = requested.length ? requested : mcps();
if (names.length === 0) {
  console.log("no MCP servers yet — scaffold one: node scripts/new.mjs mcp <name>");
  process.exit(0);
}

function probe(name) {
  const entry = path.join(root, "mcp", name, "dist", "index.js");
  if (!fs.existsSync(entry)) {
    return Promise.resolve({ name, error: `not built — cd mcp/${name} && bun install && bun run build` });
  }

  return new Promise((resolve) => {
    const child = spawn(process.execPath, [entry], { stdio: ["pipe", "pipe", "pipe"] });
    let buffer = "";
    let tools = [];
    let stderr = "";
    let settled = false;

    const finish = (error) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      child.kill();
      resolve({ name, tools, error, stderr });
    };

    const timer = setTimeout(() => finish(`timed out after ${timeoutMs}ms`), timeoutMs);

    child.on("error", (error) => finish(error.message));
    child.on("exit", (code) => finish(`exited early (code ${code})`));
    child.stderr.on("data", (chunk) => {
      stderr += chunk.toString();
    });

    child.stdout.on("data", (chunk) => {
      buffer += chunk.toString();
      let index;
      while ((index = buffer.indexOf("\n")) !== -1) {
        const line = buffer.slice(0, index).trim();
        buffer = buffer.slice(index + 1);
        if (!line) continue;
        let message;
        try {
          message = JSON.parse(line);
        } catch {
          continue;
        }
        if (message.id === 1 && message.error) finish(`initialize failed: ${message.error.message}`);
        if (message.id === 2 && message.result?.tools) {
          tools = message.result.tools;
          finish();
        }
      }
    });

    // MCP stdio framing is newline-delimited JSON-RPC.
    const send = (message) => child.stdin.write(`${JSON.stringify(message)}\n`);
    send({
      jsonrpc: "2.0",
      id: 1,
      method: "initialize",
      params: {
        protocolVersion: "2025-06-18",
        capabilities: {},
        clientInfo: { name: "perac-mcp-test", version: "0.1.0" },
      },
    });
    send({ jsonrpc: "2.0", method: "notifications/initialized" });
    send({ jsonrpc: "2.0", id: 2, method: "tools/list" });
  });
}

const results = [];
for (const name of names) results.push(await probe(name));

let failures = 0;
for (const result of results) {
  if (result.error) {
    failures += 1;
    console.error(`✗ ${result.name}: ${result.error}`);
    const hint = (result.stderr ?? "").trim().split("\n").filter(Boolean).slice(-3).join("\n");
    if (hint) console.error(hint.replace(/^/gm, "    "));
    continue;
  }
  const list = result.tools.map((tool) => tool.name).join(", ") || "(no tools)";
  console.log(`✓ ${result.name}: ${result.tools.length} tool(s) — ${list}`);
  for (const tool of result.tools) {
    if (!tool.description) console.warn(`  ! ${tool.name}: no description (the model cannot choose it)`);
  }
}

if (writeTo) {
  const file = path.resolve(writeTo);
  const existing = readJson(file, {});
  const servers = { ...(existing.mcpServers ?? {}) };
  for (const result of results) {
    if (result.error) continue;
    servers[result.name] = {
      command: process.execPath,
      args: [path.join(root, "mcp", result.name, "dist", "index.js")],
    };
  }
  const next = { ...existing, mcpServers: servers };
  fs.writeFileSync(file, `${JSON.stringify(next, null, 2)}\n`);
  console.log(`\nwrote ${Object.keys(servers).length} server(s) to ${file}`);
}

if (failures) {
  console.error(`\n${failures} of ${results.length} server(s) failed.`);
  process.exit(1);
}
console.log(`\n${results.length} server(s) passed the handshake.`);
