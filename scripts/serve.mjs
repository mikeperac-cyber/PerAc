#!/usr/bin/env node
// Serve the report on loopback, rendered per request so an edit shows on reload.
//
// The server never watches the filesystem and never caches: a request is a fresh
// `snapshot()` and `render()`, so the page is always what the commands would print.
//
//   node scripts/serve.mjs
//   node scripts/serve.mjs --port 8787 --layout editorial
import http from "node:http";
import { parseOrExit } from "./lib/cli.mjs";
import { snapshot } from "./lib/report-data.mjs";
import { render } from "./lib/report.mjs";

const SPEC = {
  name: "scripts/serve.mjs",
  summary: "Serve the workspace report on 127.0.0.1.",
  options: {
    layout: { label: "<signal|editorial>", default: "signal" },
    port: { label: "<n>", default: "8787" },
  },
};

const { options } = parseOrExit(process.argv.slice(2), SPEC);

if (options.layout !== "signal" && options.layout !== "editorial") {
  console.error(`error: unknown layout "${options.layout}" — expected signal or editorial`);
  process.exit(1);
}

const port = Number(options.port);
if (!Number.isInteger(port) || port < 0 || port > 65535) {
  console.error(`error: invalid port "${options.port}"`);
  process.exit(1);
}

const server = http.createServer((request, response) => {
  if (request.method !== "GET" || request.url !== "/") {
    response.writeHead(404, { "content-type": "text/plain; charset=utf-8" });
    response.end("not found");
    return;
  }
  const body = render(snapshot(), { layout: options.layout });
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
