# Lixh Browser MCP Server

Independent MCP Streamable HTTP adapter. The service exposes MCP tools but owns no browser runtime, user database, OAuth grant store or Worker credential.

## Runtime configuration

- `LIXH_BROWSER_MCP_GATEWAY_URL`: private Gateway origin; defaults to `http://gateway:4319`.
- `LIXH_BROWSER_MCP_RESOURCE_URI`: canonical public HTTPS resource URI ending in `/mcp`. It must exactly match Gateway `LIXH_BROWSER_RESOURCE_AUDIENCE`.
- `LIXH_BROWSER_MCP_OAUTH_ISSUER`: canonical public HTTPS OAuth issuer origin; must match Gateway `LIXH_BROWSER_OAUTH_ISSUER`.
- `LIXH_BROWSER_MCP_HOST`: listen host; defaults to `0.0.0.0`.
- `LIXH_BROWSER_MCP_PORT`: listen port; defaults to `4320`.

## Authentication and trust boundary

The MCP endpoint requires an OAuth Bearer Access Token. It forwards the exact caller token to the Gateway for every operation. The adapter does not persist, refresh, introspect, exchange or log tokens. It never accepts a user ID, role, Worker credential or ownership override as a tool argument.

The Gateway remains authoritative for token validity, user/client status, resource audience, route-specific scope and durable browser-session ownership. A 401 response advertises the RFC 9728 Protected Resource Metadata URL. Configure the public reverse proxy to route `/mcp` to this service and the OAuth endpoints / metadata to Gateway.

The MCP service is stateless across HTTP requests. It uses the MCP SDK Streamable HTTP transport without server-side MCP session IDs; the OAuth token is supplied on every request. Deploy it on a private control network behind an HTTPS reverse proxy.

## Tools

- `lixh_browser_list_sessions`
- `lixh_browser_create_session`
- `lixh_browser_navigate`
- `lixh_browser_back` / `lixh_browser_forward`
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
