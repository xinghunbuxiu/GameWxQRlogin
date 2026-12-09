# Lixh Browser Identity and OAuth Architecture

Date: 2026-12-09

Status: PostgreSQL identity, administrator-managed OAuth Clients, user-bound Consent, Authorization Code + PKCE S256, token exchange, refresh rotation and revocation are implemented and CI-tested. OAuth discovery metadata, Gateway Bearer Resource Server enforcement and an independent MCP SDK v2 adapter are implemented. CI verification is in progress; production interoperability and full protocol conformance remain open.

## 1. Decision

Use PostgreSQL as the durable identity and authorization store. The Gateway is the OAuth 2.1 Authorization Server and the authority for browser-session ownership. The `lixh-browser-mcp-server` is an independently deployable MCP protocol adapter. It validates each caller token through the Gateway before protocol handling, forwards the original token for every tool operation, and does not own browser business logic or token persistence.

The Console password login is a first-party Gateway session mechanism only. It is not an OAuth grant and must not be accepted by MCP endpoints.

## 2. Trust boundaries

- **Console**: browser-based first-party UI. Uses a Gateway-managed HttpOnly, SameSite=Strict cookie; Secure is enabled for HTTPS deployments. It never receives Worker credentials or OAuth client secrets after the one-time registration response.
- **Gateway**: authenticates users, manages OAuth Client registrations and Consent, issues and revokes OAuth tokens, validates delegated identity/scope/audience, enforces user ownership, and is the only component that can call the Worker.
- **Worker**: accepts only the Gateway-to-Worker service credential. It does not authenticate end users or OAuth clients.
- **MCP Server**: independent SDK v2 Streamable HTTP adapter, stateless per request. It requires a Bearer token, validates it against the Gateway's exact configured audience before MCP handling, forwards it unchanged for every tool call and never accepts caller-supplied user identity or Worker credentials.
- **PostgreSQL**: durable source of truth for users, client registrations, Consent, pending authorization requests, login sessions, authorization codes, access/refresh tokens, browser-session ownership and security audit events.

## 3. OAuth protocol profile

The initial delegated-user grant is Authorization Code with PKCE S256. Dynamic Client Registration is intentionally disabled; administrators register Clients through Gateway APIs.

### Implemented

- Administrator-only OAuth Client list/create/disable/enable APIs.
- Exact Redirect URI matching. Wildcard redirects, remote HTTP redirects, URI credentials and fragments are rejected.
- Public Clients use `token_endpoint_auth_method=none`; Confidential Clients use `client_secret_basic`. A generated Confidential Client secret is returned once; only its SHA-256 hash is stored.
- Authorization endpoint validates response type `code`, state, PKCE S256, registered scopes and exact resource audience.
- User authentication and explicit Consent before code issuance.
- Pending authorization requests use a random opaque identifier; only its SHA-256 hash is stored. The request is bound to the authenticated user, expires after 10 minutes and can be consumed once. The Consent POST cannot replace the original redirect URI, state, scopes, resource or PKCE challenge.
- Authorization codes are random, single-use, expire after 5 minutes and are stored only as SHA-256 hashes.
- Token endpoint validates Client authentication, Redirect URI, PKCE verifier, expiry, active user/client, resource audience and one-time code consumption in a database transaction.
- Opaque Access Tokens expire after 15 minutes; Refresh Tokens expire after 30 days. Only token hashes are persisted.
- Refresh Tokens rotate on every successful use. Reuse of a consumed token revokes the associated refresh-token family and its Access Tokens.
- Token revocation endpoint supports Access Token and Refresh Token revocation.
- The token repository can validate token expiry, revocation, active user/client, exact audience and required scopes.

### Implemented

- OAuth Authorization Server metadata at `/.well-known/oauth-authorization-server`.
- Path-specific Protected Resource metadata at `/.well-known/oauth-protected-resource/{resource-path}`.
- Gateway token validation endpoint `GET /api/oauth/validate`, bound to the configured resource audience.
- Independent MCP SDK v2 adapter using the 2026-07-28 protocol and stateless Streamable HTTP request handling.
- MCP bearer validation before initialization/tool discovery and original-token delegation for each browser tool.
- Per-operation scope enforcement remains centralized in Gateway browser routes.

### Remaining verification

- Full external MCP client interoperability and protocol conformance suite.
- Broader OAuth negative, concurrency and independent security-review coverage.

Do not claim full OAuth 2.1 interoperability until the remaining protocol and security gates pass. No implicit grant, password grant, Resource Owner Password Credentials, wildcard redirects, open redirectors or bearer tokens in URLs.

## 4. Resource and scope model

The MCP Server is the intended protected resource. Tokens are bound to an exact resource audience, not merely to a Client ID. Initial scope vocabulary:

- `browser.sessions.read`
- `browser.sessions.create`
- `browser.sessions.control`
- `browser.sessions.close`
Artifact scopes are not registered until corresponding Gateway APIs exist.

The Gateway validates token expiry, revocation, active user/client, exact resource audience and route-specific scopes on every OAuth-protected browser API request. The MCP Server validates the token before protocol handling and forwards the original Bearer Token to the Gateway for every browser operation; it never substitutes a shared Worker credential or caller-supplied user ID.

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

1. **Persistence and identity**: implemented; continue backup/restore, MFA and durable rate-limit hardening.
2. **OAuth Client registry and Authorization Server core**: implemented for registration, authorization, Consent, Authorization Code + PKCE S256, token exchange, refresh rotation and revocation. Remaining: discovery metadata and broader negative/concurrency tests.
3. **Resource authorization**: token repository validation exists. Next: protected Gateway validation/delegation interface and per-operation scope enforcement.
4. **MCP Server**: independent package/image/release; protected-resource metadata, bearer validation, scope mapping and Gateway delegation.
5. **Security verification**: cross-user/session isolation, cross-Client denial, wrong-audience denial, code replay, PKCE downgrade, redirect mismatch, refresh reuse, revoked token, expiry, restart and concurrency tests.

No phase may be described as complete until its implementation and automated tests pass. Do not claim production-ready multi-user MCP interoperability until the CI, external client and security conformance gates pass.
