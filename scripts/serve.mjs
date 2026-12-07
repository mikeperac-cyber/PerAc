#!/usr/bin/env node
// Serve the report on loopback, rendered per request so an edit shows on reload.
//
// The server never watches the filesystem and never caches a page: a request is a fresh
// `snapshot()` and `render()`, so the page is always what the commands would print.
// `--usage` and `--links` are scanned once, at startup, because they read the machine.
//
//   node scripts/serve.mjs
//   node scripts/serve.mjs --port 8787 --layout editorial
//   node scripts/serve.mjs --usage --links
//   open 'http://127.0.0.1:8787/?q=review&status=active'
import http from "node:http";
import { parseOrExit } from "./lib/cli.mjs";
import { mentions, snapshot } from "./lib/report-data.mjs";
import { render } from "./lib/report.mjs";
import { health } from "./lib/link-health.mjs";

const SPEC = {
  name: "scripts/serve.mjs",
  summary: "Serve the workspace report on 127.0.0.1.",
  flags: ["usage", "links"],
  options: {
    layout: { label: "<signal|editorial>", default: "signal" },
    port: { label: "<n>", default: "8787" },
  },
};

const { flags, options } = parseOrExit(process.argv.slice(2), SPEC);

if (options.layout !== "signal" && options.layout !== "editorial") {
  console.error(`error: unknown layout "${options.layout}" — expected signal or editorial`);
  process.exit(1);
}

const port = Number(options.port);
if (!Number.isInteger(port) || port < 0 || port > 65535) {
  console.error(`error: invalid port "${options.port}"`);
  process.exit(1);
}

// Expensive, machine-specific work happens once; a request only re-renders the repo.
const mentioned = flags.usage ? mentions() : null;
const links = flags.links ? health() : null;

const server = http.createServer((request, response) => {
  // The URL is parsed, not compared as a string: `/?q=review` is the page with a filter,
  // not a 404. Any other path still is one.
  let url;
  try {
    url = new URL(request.url, `http://127.0.0.1:${server.address().port}`);
  } catch {
    response.writeHead(400, { "content-type": "text/plain; charset=utf-8" });
    response.end("bad request");
    return;
  }
  if (request.method !== "GET" || url.pathname !== "/") {
    response.writeHead(404, { "content-type": "text/plain; charset=utf-8" });
    response.end("not found");
    return;
  }
  const layout = url.searchParams.get("layout") ?? options.layout;
  if (layout !== "signal" && layout !== "editorial") {
    response.writeHead(400, { "content-type": "text/plain; charset=utf-8" });
    response.end(`unknown layout "${layout}" — expected signal or editorial`);
    return;
  }
  let body;
  try {
    body = render(snapshot({ mentioned, links }), { layout });
  } catch (error) {
    console.error(`error: failed to render report (${error.message})`);
    response.writeHead(500, { "content-type": "text/plain; charset=utf-8" });
    response.end("internal server error");
    return;
  }
  response.writeHead(200, {
    "content-type": "text/html; charset=utf-8",
    "cache-control": "no-store",
  });
  response.end(body);
});

server.on("error", (error) => {
  console.error(`error: cannot listen on 127.0.0.1:${options.port} (${error.code})`);
  process.exit(1);
});

// 127.0.0.1 only: the page is a local tool, not something on the network.
server.listen(port, "127.0.0.1", () => {
  console.log(`http://127.0.0.1:${server.address().port}`);
});
