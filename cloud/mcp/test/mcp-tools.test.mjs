import test from "node:test";
import assert from "node:assert/strict";
import { Client, InMemoryTransport } from "@modelcontextprotocol/client";
import { createMcpServer } from "../src/server.mjs";

const accessToken = "B".repeat(43);
const sessionId = "123e4567-e89b-42d3-a456-426614174000";
const tabId = "123e4567-e89b-42d3-a456-426614174001";

async function connectedClient(gateway) {
  const server = createMcpServer({ gateway, accessToken });
  const client = new Client({ name: "lixh-mcp-test-client", version: "1.0.0" });
  const [clientTransport, serverTransport] = InMemoryTransport.createLinkedPair();
  await server.connect(serverTransport);
  await client.connect(clientTransport);
  return { client, server, clientTransport, serverTransport };
}

test("publishes the browser tool contract through MCP", async () => {
  const { client, server } = await connectedClient({ request: async () => ({ kind: "json", data: { sessions: [] } }) });
  try {
    const result = await client.listTools();
    const names = result.tools.map(tool => tool.name);
    assert.equal(names.length, 13);
    assert.ok(names.includes("lixh_browser_create_session"));
    assert.ok(names.includes("lixh_browser_perform_action"));
    assert.ok(names.includes("lixh_browser_screenshot"));
  } finally {
    await client.close();
    await server.close();
  }
});

test("passes the caller token and server-derived session path to Gateway", async () => {
  let request;
  const { client, server } = await connectedClient({
    request: async input => {
      request = input;
      return { kind: "json", data: { event: { outcome: "success" } } };
    }
  });
  try {
    const result = await client.callTool({
      name: "lixh_browser_navigate",
      arguments: { session_id: sessionId, url: "https://example.com/" }
    });
    assert.equal(result.isError, undefined);
    assert.deepEqual(request, {
      token: accessToken,
      path: `/api/lixh-browser/sessions/${sessionId}`,
      method: "POST",
      body: { url: "https://example.com/" }
    });
  } finally {
    await client.close();
    await server.close();
  }
});

test("validates tool arguments before a Gateway call", async () => {
  let called = false;
  const { client, server } = await connectedClient({
    request: async () => { called = true; return { kind: "json", data: {} }; }
  });
  try {
    const result = await client.callTool({
      name: "lixh_browser_perform_action",
      arguments: { session_id: sessionId, action: { type: "evaluate", script: "process.env" } }
    });
    assert.equal(result.isError, true);
    assert.equal(called, false);
  } finally {
    await client.close();
    await server.close();
  }
});

test("returns screenshot bytes as MCP image content", async () => {
  const { client, server } = await connectedClient({
    request: async () => ({ kind: "image", mimeType: "image/jpeg", data: Buffer.from([0xff, 0xd8, 0xff]) })
  });
  try {
    const result = await client.callTool({
      name: "lixh_browser_screenshot",
      arguments: { session_id: sessionId }
    });
    assert.equal(result.content[0].type, "image");
    assert.equal(result.content[0].mimeType, "image/jpeg");
    assert.equal(result.content[0].data, "/9j/");
  } finally {
    await client.close();
    await server.close();
  }
});

test("validates tab identifiers before constructing Gateway routes", async () => {
  let called = false;
  const { client, server } = await connectedClient({
    request: async () => { called = true; return { kind: "json", data: {} }; }
  });
  try {
    const result = await client.callTool({
      name: "lixh_browser_close_tab",
      arguments: { session_id: sessionId, tab_id: "not-a-uuid" }
    });
    assert.equal(result.isError, true);
    assert.equal(called, false);
  } finally {
    await client.close();
    await server.close();
  }
});

test("rejects non-HTTP navigation schemes before reaching Gateway", async () => {
  let called = false;
  const { client, server } = await connectedClient({
    request: async () => { called = true; return { kind: "json", data: {} }; }
  });
  try {
    const result = await client.callTool({
      name: "lixh_browser_navigate",
      arguments: { session_id: sessionId, url: "javascript:alert(1)" }
    });
    assert.equal(result.isError, true);
    assert.equal(called, false);
  } finally {
    await client.close();
    await server.close();
  }
});
