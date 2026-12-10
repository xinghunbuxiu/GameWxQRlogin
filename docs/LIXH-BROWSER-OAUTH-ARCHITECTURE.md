# Lixh Browser Identity and OAuth Architecture

Date: 2026-12-10

Status: PostgreSQL identity, user-bound Consent, Authorization Code + PKCE S256, `offline_access`-gated refresh-token rotation, Gateway resource/scope enforcement, allowlisted CIMD client identification and the independent MCP SDK v2 adapter are implemented. MCP tools are discoverable without a token and return tool-level OAuth challenges; the Gateway validates the caller token before every browser operation. CI verifies the official MCP Client, OAuth store logic, CIMD validation and Docker runtime. A real external ChatGPT OAuth authorization session against a deployed HTTPS endpoint has not yet been completed; no production deployment is claimed.

## 1. Decision

Use PostgreSQL as the durable identity and authorization store. The Gateway is the OAuth 2.1 Authorization Server and the authority for browser-session ownership. The `lixh-browser-mcp-server` is an independently deployable MCP protocol adapter. It exposes tool metadata anonymously, declares per-tool OAuth security schemes, validates the caller token through Gateway at each tool invocation, forwards the original token for browser operations, and does not own browser business logic or token persistence.

The Console password login is a first-party Gateway session mechanism only. It is not an OAuth grant and must not be accepted by MCP endpoints.

## 2. Trust boundaries

- **Console**: browser-based first-party UI. Uses a Gateway-managed HttpOnly, SameSite=Strict cookie; Secure is enabled for HTTPS deployments. It never receives Worker credentials or OAuth client secrets after the one-time registration response.
- **Gateway**: authenticates users, manages OAuth Client registrations and Consent, issues and revokes OAuth tokens, validates delegated identity/scope/audience, enforces user ownership, and is the only component that can call the Worker.
- **Worker**: accepts only the Gateway-to-Worker service credential. It does not authenticate end users or OAuth clients.
- **MCP Server**: independent SDK v2 Streamable HTTP adapter, stateless per request. It permits protocol discovery without a token; every tool declares its required OAuth scope. Tool calls validate the caller token through Gateway and return `_meta["mcp/www_authenticate"]` when authorization is missing or insufficient. The original token is forwarded unchanged for browser operations.
- **PostgreSQL**: durable source of truth for users, client registrations, Consent, pending authorization requests, login sessions, authorization codes, access/refresh tokens, browser-session ownership and security audit events.

## 3. OAuth protocol profile

The initial delegated-user grant is Authorization Code with PKCE S256. Dynamic Client Registration is disabled. Administrators can pre-register OAuth Clients through Gateway APIs; optional CIMD support can be enabled for an exact HTTPS hostname allowlist. CIMD documents create public clients with only the configured resource audience and server-supported scopes. `authorization_response_iss_parameter_supported` is false; clients must use callback-specific redirect URIs and matching callback-specific Client ID Metadata Documents.

### Implemented

- Administrator-only OAuth Client list/create/disable/enable APIs.
- Exact Redirect URI matching. Wildcard redirects, remote HTTP redirects, URI credentials and fragments are rejected.
- Public Clients use `token_endpoint_auth_method=none`; Confidential Clients use `client_secret_basic`. A generated Confidential Client secret is returned once; only its SHA-256 hash is stored.
- Authorization endpoint validates response type `code`, state, PKCE S256, registered scopes and exact resource audience.
- User authentication and explicit Consent before code issuance. An unauthenticated authorization request redirects to the Console login page and returns only to the same-origin `/oauth/authorize` path after successful login.
- Pending authorization requests use a random opaque identifier; only its SHA-256 hash is stored. The request is bound to the authenticated user, expires after 10 minutes and can be consumed once. The Consent POST cannot replace the original redirect URI, state, scopes, resource or PKCE challenge.
- Authorization codes are random, single-use, expire after 5 minutes and are stored only as SHA-256 hashes.
- Token endpoint validates Client authentication, Redirect URI, PKCE verifier, expiry, active user/client, resource audience and one-time code consumption in a database transaction.
- Opaque Access Tokens expire after 15 minutes; Refresh Tokens expire after 30 days. Only token hashes are persisted. A Refresh Token is issued only when the authorization grant includes `offline_access`.
- Refresh Tokens rotate on every successful use. Reuse of a consumed token revokes the associated refresh-token family and its Access Tokens.
- Token revocation endpoint supports Access Token and Refresh Token revocation.
- The token repository can validate token expiry, revocation, active user/client, exact audience and required scopes.

### Implemented

- OAuth Authorization Server metadata at `/.well-known/oauth-authorization-server`, advertising `offline_access` and CIMD support only when a metadata-document host allowlist is configured. The server does not advertise DCR.
- Path-specific Protected Resource metadata at `/.well-known/oauth-protected-resource/{resource-path}`.
- Gateway token validation endpoint `GET /api/oauth/validate`, bound to the configured resource audience.
- Independent MCP SDK v2 adapter using the 2026-07-28 protocol and stateless Streamable HTTP request handling.
- Per-tool OAuth `securitySchemes` and MCP `mcp/www_authenticate` challenges, allowing ChatGPT to discover tools before authorization and open its OAuth linking flow on a protected tool call.
- Allowlisted CIMD support for ChatGPT client metadata documents. The Gateway only fetches HTTPS metadata from explicitly configured hostnames, rejects redirects, applies a 5-second timeout and 16 KiB response cap, and only accepts public-client `none` authentication.
- Cross-service integration coverage starts the real Gateway and MCP Node processes against PostgreSQL and a mock Worker; it completes the PKCE token flow, discovers tools anonymously, creates and lists a user-owned browser session through MCP, and checks missing/invalid-token OAuth challenges.
- Anonymous MCP tool discovery with per-tool OAuth `securitySchemes`; tool invocation validates the caller token through Gateway and returns `_meta["mcp/www_authenticate"]` for ChatGPT authorization UI.
- Original-token delegation for each browser tool; Gateway re-enforces route-specific scopes and session ownership.
- Per-operation scope enforcement remains centralized in Gateway browser routes.

### Remaining verification

- Complete a real ChatGPT connection using CIMD against a deployed HTTPS endpoint, including Console login, Consent, Authorization Code + PKCE, `offline_access` refresh, tool discovery, tool call, revocation and reconnect.
- Verify the production reverse proxy routes `/api/*`, `/oauth/*`, both OAuth discovery paths and `/mcp` to their correct services under one HTTPS origin.
- Decide whether to add Authorization Response Issuer (`iss`) support to enable ChatGPT's stable redirect URI; the current implementation intentionally uses callback-specific redirect URIs.
- Expand OAuth negative and concurrency coverage, including code replay, refresh-token family replay, simultaneous token use, expiry boundaries and revocation races.
- Complete an independent security review and deployment backup/restore exercise.

Do not claim full external OAuth 2.1 / MCP interoperability until the remaining protocol and security gates pass. No implicit grant, password grant, Resource Owner Password Credentials, wildcard redirects, open redirectors or bearer tokens in URLs.

## 4. Resource and scope model

The MCP Server is the intended protected resource. Tokens are bound to an exact resource audience, not merely to a Client ID. Browser API scopes:

- `browser.sessions.read`
- `browser.sessions.create`
- `browser.sessions.control`
- `browser.sessions.close`

Grant-maintenance scope:

- `offline_access` — explicitly requests a refresh token and does not grant access to a browser API route.

Artifact scopes are not registered until corresponding Gateway APIs exist.

The Gateway validates token expiry, revocation, active user/client, exact resource audience and route-specific scopes on every OAuth-protected browser API request. The MCP Server permits anonymous tool discovery, validates the caller token inside each protected tool invocation, returns the tool-level OAuth challenge when needed and forwards the original Bearer Token to the Gateway for every browser operation; it never substitutes a shared Worker credential or caller-supplied user ID.

A token is valid only when the user and Client are active, the token is unexpired and not revoked, the resource audience matches exactly, and every required scope is present.

## 5. User and browser-session isolation

- Every browser session is durably owned by one user in `browser_session_ownership`.
- Every session list/detail/action/close operation checks the authenticated owner. OAuth scope enforcement is applied by Gateway routes before Worker delegation.
- User A cannot infer User B's session existence from different error responses; use consistent not-found behavior for unauthorized ownership.
- Worker session IDs are opaque references, not authorization credentials.
- Worker restart reconciliation marks missing Worker sessions closed; Gateway restart does not lose ownership records.
- Logout revokes the browser login session. OAuth token revocation is a separate protocol operation.
- Consent is stored per user + Client with the granted scope set. Disabling a Client revokes its active Consent and existing tokens.

## 6. Credential and secret handling

- Passwords: scrypt with per-password salt and explicit parameters; never reversible encryption or plaintext.
- Authorization codes, pending authorization IDs, access tokens, refresh tokens and login session IDs: high entropy; only SHA-256 hashes are stored.
- Confidential Client secrets: high entropy, returned once and stored only as a SHA-256 hash.
- Secrets are never logged, placed in URLs or included in browser artifacts.
- PostgreSQL is private to the control network and requires a persistent volume, health checks and a backup/restore procedure.
- Worker bearer credentials remain server-side and are never exposed to Console or OAuth Clients.

## 7. Persistence model

Migrations `0001` through `0006` establish users, OAuth Clients, Consent, resource-bound credentials, user roles, Access/Refresh Tokens, pending authorization requests, login sessions, browser-session ownership and security audit events.

Implemented and CI-tested: PostgreSQL 16 service, checksum-verified migration runner, transaction-safe administrator bootstrap, salted scrypt password hashes, opaque hashed login sessions, durable browser-session ownership, administrator Client registration, exact redirect/resource/scope validation, user-bound single-use Consent, PKCE S256 code exchange, hashed opaque Access/Refresh Tokens, refresh rotation/replay-family revocation and token revocation.

Implemented: independent MCP adapter with per-request bearer prevalidation and Gateway delegation. Not yet implemented: full external protocol conformance, backup/restore verification, complete user lifecycle UI, MFA and durable login-rate-limit state. A schema column or repository method alone does not mean a protocol integration is complete.

## 8. Implementation sequence and acceptance gates

1. **Persistence and identity**: implemented and CI-tested; remaining hardening includes backup/restore verification, MFA and durable rate-limit state.
2. **OAuth Client registry and Authorization Server core**: registration, authorization, Consent, Authorization Code + PKCE S256, token exchange, refresh rotation, revocation and discovery metadata are implemented and CI-tested. Broader negative/concurrency tests remain.
3. **Resource authorization**: Gateway protected-resource metadata, audience-bound token validation and per-operation scope enforcement are implemented and CI-tested.
4. **MCP Server**: independent package and container service, protected-resource challenge, pre-protocol Bearer validation, official SDK v2 Streamable HTTP handling and Gateway delegation are implemented and CI-tested. External client onboarding remains.
5. **Security verification**: core user/session isolation, wrong-audience denial, client state, PKCE, token rotation/revocation and restart persistence have automated coverage. Expand cross-user and cross-client adversarial cases, code/refresh replay races, expiry boundaries and independent review.

No phase may be described as complete until its implementation and automated tests pass. Do not claim production-ready multi-user MCP interoperability until the CI, external client and security conformance gates pass.
