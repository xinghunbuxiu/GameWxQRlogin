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
| Future protocol adapter | Lixh Browser MCP Server |
| Future MCP package/module | `lixh-browser-mcp-server` |
| Future MCP service identifier | `lixh-browser-mcp` |

Product identity, deployable module names, service identifiers, environment variables and historical Git references are separate namespaces. A historical branch name is not a product identifier and is not renamed as part of a source migration.

## Current cloud module conventions

- Worker environment variables use the `LIXH_BROWSER_WORKER_*` prefix, with shared deployment settings under `LIXH_BROWSER_*`.
- Gateway environment variables use the `LIXH_BROWSER_GATEWAY_*` prefix and shared `LIXH_BROWSER_*` settings.
- Worker and Gateway health responses expose stable service identifiers: `lixh-browser-worker` and `lixh-browser-gateway`.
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

The Gateway now persists user identities, salted scrypt password hashes, opaque login-session hashes, admin/user roles and browser-session ownership in PostgreSQL. The initial administrator is created once from bootstrap environment configuration. Administrators can create users, list accounts and disable or reactivate accounts. Cross-user session isolation is integration-tested. This is not yet an OAuth 2.1 authorization server: MFA, password reset, consent, token issuance, delegated scopes and MCP authorization remain unimplemented.

The future MCP Server must be an independently installable/publishable protocol adapter. It must delegate business operations to the Gateway rather than duplicate Worker/session logic. OAuth 2.0 authorization, caller identity propagation, per-user/session ownership and least-privilege scopes must be implemented and tested before claiming multi-user MCP support.

## Migration acceptance checks

- No old `GAMEPILOT_*` environment variable remains in the current Worker/Gateway/Console/deploy/CI path.
- No old `/api/gamepilot` route or `gp_console` cookie remains in the current cloud-console path.
- CI builds the Console, tests Gateway and Worker, validates deployment configuration and runs the container smoke test.
- The legacy remote-server implementation and historical branch references remain unchanged unless a separately reviewed migration explicitly targets them.
