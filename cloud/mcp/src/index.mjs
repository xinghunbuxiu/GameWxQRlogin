import { createServer } from "node:http";
import { StreamableHTTPServerTransport } from "@modelcontextprotocol/sdk/server/streamableHttp.js";
import { loadConfig } from "./config.mjs";
import { createGatewayClient } from "./gateway-client.mjs";
import { createMcpServer } from "./server.mjs";

const config = loadConfig();
const gateway = createGatewayClient({ baseUrl: config.gatewayUrl });
const maxRequestBytes = 1024 * 1024;

function sendJson(res, status, payload, headers = {}) {
  res.writeHead(status, {
    "content-type": "application/json; charset=utf-8",
    "cache-control": "no-store",
    "x-content-type-options": "nosniff",
    "referrer-policy": "no-referrer",
    ...headers
  });
  res.end(JSON.stringify(payload));
}

function bearerToken(req) {
  const value = req.headers.authorization ?? "";
  const match = value.match(/^Bearer ([A-Za-z0-9_-]{43})$/);
  return match?.[1] ?? null;
}

async function readRequestBody(req) {
  let size = 0;
  const chunks = [];
  for await (const chunk of req) {
    const value = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
    size += value.length;
    if (size > maxRequestBytes) throw new Error("request body too large");
    chunks.push(value);
  }
  if (!chunks.length) return undefined;
  return JSON.parse(Buffer.concat(chunks).toString("utf8"));
}

const server = createServer(async (req, res) => {
  const url = new URL(req.url ?? "/", `http://${req.headers.host ?? "localhost"}`);
  if (req.method === "GET" && url.pathname === "/health") {
    return sendJson(res, 200, { ok: true, service: "lixh-browser-mcp" });
  }
  if (url.pathname !== config.endpointPath) return sendJson(res, 404, { error: "not found" });
  if (!["POST", "GET", "DELETE"].includes(req.method ?? "")) {
    res.writeHead(405, { allow: "POST, GET, DELETE" });
    return res.end();
  }
  const token = bearerToken(req);
  if (!token) {
    return sendJson(res, 401, { error: "Bearer token required" }, {
      "www-authenticate": `Bearer resource_metadata="${config.metadataUrl}"`
    });
  }
  try {
    const body = req.method === "POST" ? await readRequestBody(req) : undefined;
    const mcp = createMcpServer({ gateway, accessToken: token });
    const transport = new StreamableHTTPServerTransport({ sessionIdGenerator: undefined });
    await mcp.connect(transport);
    await transport.handleRequest(req, res, body);
    if (!res.writableEnded) {
      res.once("close", () => { void transport.close(); void mcp.close(); });
    } else {
      await transport.close();
      await mcp.close();
    }
  } catch (error) {
    if (!res.headersSent) sendJson(res, 400, { error: error instanceof Error ? error.message : "invalid MCP request" });
    else res.destroy();
  }
});

server.listen(config.port, config.host, () => {
  process.stdout.write(`Lixh Browser MCP Server listening on ${config.host}:${config.port}/mcp\\n`);
});

function shutdown() {
  server.close(error => {
    if (error) {
      process.stderr.write(`MCP server shutdown failed: ${error.message}\\n`);
      process.exitCode = 1;
    }
  });
  server.closeIdleConnections();
}
process.once("SIGINT", shutdown);
process.once("SIGTERM", shutdown);
