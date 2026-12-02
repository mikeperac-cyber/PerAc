#!/usr/bin/env node
import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { StdioServerTransport } from "@modelcontextprotocol/sdk/server/stdio.js";
import { z } from "zod";

const SERVER_NAME = "mcp-template";
const SERVER_VERSION = "0.1.0";

const server = new McpServer({ name: SERVER_NAME, version: SERVER_VERSION });

// Replace this tool with the real one. Tool names are snake_case; every input field
// gets a .describe() because that is what the model reads.
server.registerTool(
  "echo",
  {
    title: "Echo",
    description: "Return the text it was given unchanged. Placeholder tool.",
    inputSchema: {
      text: z.string().min(1).describe("Text to echo back"),
    },
  },
  async ({ text }) => ({
    content: [{ type: "text", text }],
  }),
);

async function main(): Promise<void> {
  // stdout is the MCP protocol channel — diagnostics go to stderr only.
  await server.connect(new StdioServerTransport());
  console.error(`${SERVER_NAME} ${SERVER_VERSION} ready on stdio`);
}

main().catch((error: unknown) => {
  console.error("fatal:", error);
  process.exit(1);
});
