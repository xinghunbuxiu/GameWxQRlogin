# Lixh Browser Naming and Repository Boundaries

Date: 2026-12-09  
Status: Accepted naming baseline; canonical Lixh Browser migration is in place.

## Canonical product identifiers

| Concern | Canonical identifier |
|---|---|
| Product | Lixh Browser |
| PC management UI | Lixh Browser Console |
| Server-side browser execution | Lixh Browser Worker |
| Same-origin backend | Lixh Browser Gateway |
| Protocol adapter | Lixh Browser MCP Server |
| MCP package/module | `lixh-browser-mcp-server` (`cloud/mcp`) |
| MCP service identifier | `lixh-browser-mcp` |

Product identity, deployable module names, service identifiers, environment variables and historical Git references are separate namespaces. A historical branch name is not a product identifier and is not renamed as part of a source migration.

## Current cloud module conventions

- Worker environment variables use the `LIXH_BROWSER_WORKER_*` prefix, with shared deployment settings under `LIXH_BROWSER_*`.
- Gateway environment variables use the `LIXH_BROWSER_GATEWAY_*` prefix and shared `LIXH_BROWSER_*` settings.
- Worker, Gateway and MCP health responses expose stable service identifiers: `lixh-browser-worker`, `lixh-browser-gateway` and `lixh-browser-mcp`.
- MCP Streamable HTTP endpoint is `/mcp`; the Compose service listens on port `4320` and is published on host loopback only for reverse-proxy access.
- Console APIs are rooted at `/api/lixh-browser`.
- The browser session cookie is named `lixh_browser_console`.
- Container artifact storage is rooted at `/var/lib/lixh-browser`.
- Node package names use the `@lixh-browser/` scope.

Do not retain old environment-variable aliases or dual-name fallbacks after migration. Update producers, consumers, tests, examples, compose configuration and CI together.

## Explicitly excluded legacy implementation

The repository also contains a separate historical remote-server implementation under `cloud/server`, with its own workflow `.github/workflows/gamepilot-remote-server.yml` and branch `feature/gamepilot-cloud-remote-mvp`.

That service is not the current Playwright Worker/Gateway/Console product line. Its database, package, health identifier, deployment resources and workflow are intentionally excluded from this naming migration. Do not mass-replace its identifiers or merge its runtime responsibilities into Lixh Browser.

The current Playwright feature branch remains `feature/gamepilot-playwright-cloud-v1` for continuity with the open Draft PR. Branch renaming is a separate repository operation and is not required for canonical product naming.

## Authentication and MCP boundary

The Gateway persists user identities, salted scrypt password hashes, opaque login-session hashes, admin/user roles and browser-session ownership in PostgreSQL. It also implements administrator-managed OAuth Clients, user Consent, Authorization Code + PKCE S256, opaque Access/Refresh Tokens, refresh rotation/replay detection, revocation, discovery metadata and route-level Bearer scope enforcement. MFA, password reset, full user-management UI and durable login throttling remain outstanding.

The independent MCP Server is implemented under `cloud/mcp` with the official MCP TypeScript SDK v2, stateless Streamable HTTP, 13 browser tools and a separate Compose service. It validates each token against the Gateway before MCP handling and forwards the original token for each operation. It does not own identity, token persistence, browser runtime or Worker credentials. External-client interoperability and full protocol conformance are still required before production-ready status.

## Migration acceptance checks

- No old `GAMEPILOT_*` environment variable remains in the current Worker/Gateway/Console/deploy/CI path.
- No old `/api/gamepilot` route or `gp_console` cookie remains in the current cloud-console path.
- CI builds the Console, tests Gateway and Worker, validates deployment configuration and runs the container smoke test.
- The legacy remote-server implementation and historical branch references remain unchanged unless a separately reviewed migration explicitly targets them.
