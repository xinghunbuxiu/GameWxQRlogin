import { McpServer } from "@modelcontextprotocol/server";
import { registerBrowserTools } from "./tools.mjs";

export function createMcpServer({ gateway, accessToken }) {
  const server = new McpServer({
    name: "lixh-browser-mcp-server",
    version: "0.1.0"
  }, {
    capabilities: { tools: {} }
  });
  registerBrowserTools(server, gateway, accessToken);
  return server;
}
