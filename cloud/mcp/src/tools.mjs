import { z } from "zod";

const sessionId = z.string().uuid();
const tabId = z.string().uuid();
const actionSchema = z.discriminatedUnion("type", [
  z.object({ type: z.literal("click"), selector: z.string().min(1).max(256), timeoutMs: z.number().int().optional() }).strict(),
  z.object({ type: z.literal("fill"), selector: z.string().min(1).max(256), value: z.string().max(2048), timeoutMs: z.number().int().optional() }).strict(),
  z.object({ type: z.literal("type"), selector: z.string().min(1).max(256), value: z.string().max(2048), timeoutMs: z.number().int().optional() }).strict(),
  z.object({ type: z.literal("scroll"), selector: z.string().min(1).max(256), timeoutMs: z.number().int().optional() }).strict(),
  z.object({ type: z.literal("wait"), selector: z.string().min(1).max(256), timeoutMs: z.number().int().optional() }).strict(),
  z.object({ type: z.literal("select"), selector: z.string().min(1).max(256), value: z.string().max(2048), timeoutMs: z.number().int().optional() }).strict(),
  z.object({ type: z.literal("press"), selector: z.string().min(1).max(256), value: z.string().max(2048), timeoutMs: z.number().int().optional() }).strict(),
  z.object({ type: z.literal("click_at"), x: z.number().int().nonnegative(), y: z.number().int().nonnegative() }).strict(),
  z.object({ type: z.literal("drag"), x: z.number().int().nonnegative(), y: z.number().int().nonnegative(), toX: z.number().int().nonnegative(), toY: z.number().int().nonnegative() }).strict(),
  z.object({ type: z.literal("wheel"), deltaX: z.number().int(), deltaY: z.number().int() }).strict()
]);

function textResult(data) {
  return { content: [{ type: "text", text: JSON.stringify(data) }] };
}
function register(server, gateway, token, name, description, inputSchema, invoke) {
  server.registerTool(name, { description, inputSchema }, async args => {
    try {
      const result = await invoke(args);
      if (result?.kind === "image") {
        return { content: [{ type: "image", data: result.data.toString("base64"), mimeType: result.mimeType }] };
      }
      return textResult(result?.data ?? result);
    } catch (error) {
      return { ...textResult({ error: error instanceof Error ? error.message : "Browser operation failed" }), isError: true };
    }
  });
  return gateway;
}

export function registerBrowserTools(server, gateway, token) {
  const call = (path, method = "GET", body) => gateway.request({ token, path, method, body });
  const sessionPath = id => `/api/lixh-browser/sessions/${id}`;

  register(server, gateway, token, "lixh_browser_list_sessions",
    "List browser sessions owned by the authenticated OAuth user.",
    {}, () => call("/api/lixh-browser/sessions"));

  register(server, gateway, token, "lixh_browser_create_session",
    "Create an isolated Android (Chromium) or iPhone (WebKit) browser session for the authenticated user.",
    { profile: z.enum(["android", "iphone"]) },
    ({ profile }) => call("/api/lixh-browser/sessions", "POST", { profile }));

  register(server, gateway, token, "lixh_browser_navigate",
    "Navigate the active tab in one of your browser sessions to an HTTP or HTTPS URL.",
    { session_id: sessionId, url: z.string().url().max(2048) },
    ({ session_id, url }) => call(sessionPath(session_id), "POST", { url }));

  for (const direction of ["back", "forward"]) {
    register(server, gateway, token, `lixh_browser_${direction}`,
      `Navigate the active tab ${direction} in browser history.`,
      { session_id: sessionId },
      ({ session_id }) => call(`${sessionPath(session_id)}/${direction}`, "POST"));
  }

  register(server, gateway, token, "lixh_browser_list_tabs",
    "List tabs in one of your browser sessions.",
    { session_id: sessionId },
    ({ session_id }) => call(`${sessionPath(session_id)}/tabs`));

  register(server, gateway, token, "lixh_browser_create_tab",
    "Create a new blank tab and make it active.",
    { session_id: sessionId },
    ({ session_id }) => call(`${sessionPath(session_id)}/tabs`, "POST"));

  register(server, gateway, token, "lixh_browser_activate_tab",
    "Activate one of your existing tabs.",
    { session_id: sessionId, tab_id: tabId },
    ({ session_id, tab_id }) => call(`${sessionPath(session_id)}/tabs/${tab_id}/activate`, "POST"));

  register(server, gateway, token, "lixh_browser_close_tab",
    "Close one of your tabs. The last remaining tab cannot be closed.",
    { session_id: sessionId, tab_id: tabId },
    ({ session_id, tab_id }) => call(`${sessionPath(session_id)}/tabs/${tab_id}/close`, "POST"));

  register(server, gateway, token, "lixh_browser_perform_action",
    "Perform a validated browser interaction in the active tab. Supported actions: click, fill, type, scroll, wait, select, press, click_at, drag and wheel.",
    { session_id: sessionId, action: actionSchema },
    ({ session_id, action }) => call(`${sessionPath(session_id)}/actions`, "POST", action));

  register(server, gateway, token, "lixh_browser_list_events",
    "Read the bounded event timeline for one of your browser sessions.",
    { session_id: sessionId },
    ({ session_id }) => call(`${sessionPath(session_id)}/events`));

  register(server, gateway, token, "lixh_browser_screenshot",
    "Capture the current viewport of your active browser tab.",
    { session_id: sessionId },
    ({ session_id }) => call(`${sessionPath(session_id)}/screenshot`));

  register(server, gateway, token, "lixh_browser_close_session",
    "Close one of your browser sessions and release its runtime resources.",
    { session_id: sessionId },
    ({ session_id }) => call(`${sessionPath(session_id)}/close`, "POST"));
}
