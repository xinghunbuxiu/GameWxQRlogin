# Lixh Browser MCP Server

Independent MCP Streamable HTTP adapter (`lixh-browser-mcp-server`) built on the official MCP TypeScript SDK v2 (2026-07-28 protocol). The service exposes MCP tools but owns no browser runtime, user database, OAuth grant store or Worker credential.

## Runtime configuration

- `LIXH_BROWSER_MCP_GATEWAY_URL`: private Gateway origin; defaults to `http://gateway:4319`.
- `LIXH_BROWSER_MCP_RESOURCE_URI`: canonical public HTTPS resource URI ending in `/mcp`. It must exactly match Gateway `LIXH_BROWSER_RESOURCE_AUDIENCE`.
- `LIXH_BROWSER_MCP_OAUTH_ISSUER`: canonical public HTTPS OAuth issuer origin; must match Gateway `LIXH_BROWSER_OAUTH_ISSUER`. The issuer and `/mcp` resource URI must share the same public origin.
- `LIXH_BROWSER_MCP_HOST`: listen host; defaults to `0.0.0.0`.
- `LIXH_BROWSER_MCP_PORT`: listen port; defaults to `4320`.

## Authentication and trust boundary

The MCP endpoint allows unauthenticated protocol discovery so ChatGPT can read the tool catalog. Every browser tool declares an OAuth securitySchemes entry with its required scope. Tool invocation validates the caller token against the Gateway's audience-bound token validation endpoint; missing, expired or insufficiently scoped tokens produce a tool error containing mcp/www_authenticate and the Protected Resource Metadata URL. The same caller token is forwarded to Gateway for the browser operation. The adapter does not persist, refresh, exchange or log tokens. It never accepts a user ID, role, Worker credential or ownership override as a tool argument.

The Gateway remains authoritative for token validity, user/client status, resource audience, route-specific scope and durable browser-session ownership. The adapter rejects cross-origin browser requests; the public reverse proxy must enforce HTTPS and an allow-list for Host headers. The MCP authentication challenge advertises the RFC 9728 Protected Resource Metadata URL. Configure the public reverse proxy to route `/mcp` to this service and the OAuth endpoints / metadata to Gateway.

The MCP service is stateless across HTTP requests and uses the SDK v2 per-request handler. It supports the current 2026-07-28 protocol and the SDK's stateless 2025-era compatibility path, allowing MCP clients on either protocol revision to connect. The OAuth token is revalidated on every tool invocation; anonymous tool discovery does not access browser data. Deploy it on a private control network behind an HTTPS reverse proxy.

## Tools

- `lixh_browser_list_sessions`
- `lixh_browser_create_session`
- `lixh_browser_navigate`
- `lixh_browser_go_back` / `lixh_browser_go_forward`
- `lixh_browser_list_tabs` / `lixh_browser_create_tab`
- `lixh_browser_activate_tab` / `lixh_browser_close_tab`
- `lixh_browser_perform_action`
- `lixh_browser_list_events`
- `lixh_browser_screenshot`
- `lixh_browser_close_session`

OAuth scopes are enforced by Gateway on every corresponding API call: session read, create, control and close are separate permissions. Screenshot results are returned as MCP image content.

## Development

```sh
npm install
npm test
npm start
```

The Gateway test suite also launches this service as a child process to verify the full OAuth-to-MCP path. For that cross-service test, install dependencies in both `cloud/mcp` and `cloud/gateway`; PostgreSQL is required for the Gateway integration suite.
