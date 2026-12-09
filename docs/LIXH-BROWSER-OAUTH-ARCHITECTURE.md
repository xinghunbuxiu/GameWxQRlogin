# Lixh Browser Identity and OAuth Architecture

Date: 2026-12-09  
Status: Architecture decision; durable identity, administrator Client registry, authorization/Consent, PKCE token exchange, refresh rotation and revocation are implemented and CI-tested. OAuth discovery and Resource Server integration remain incomplete.

## 1. Decision

Use PostgreSQL as the durable identity and authorization store. The Gateway is the OAuth 2.1 Authorization Server and the authority for browser-session ownership. The future `lixh-browser-mcp-server` is an independently deployable OAuth-protected Resource Server / MCP protocol adapter. It delegates every browser operation to the Gateway and does not own browser business logic.

The Console password login remains a first-party Gateway session mechanism only. It is not an OAuth grant and must not be accepted by MCP endpoints.

## 2. Trust boundaries

- **Console**: browser-based first-party UI. Uses a Gateway-managed, HttpOnly, Secure, SameSite cookie. It never receives Worker credentials or OAuth signing/pepper secrets.
- **Gateway**: authenticates users, manages consent, issues and revokes OAuth tokens, enforces scopes and user ownership, and is the only component that can call the Worker.
- **Worker**: accepts only the Gateway-to-Worker service credential. It does not authenticate end users or OAuth clients.
- **MCP Server**: validates the bearer token for its own resource audience, maps the delegated caller identity/scopes to Gateway requests, and exposes only the MCP protocol surface.
- **PostgreSQL**: durable source of truth for users, client registrations, consent, login sessions, authorization codes, access/refresh tokens, browser-session ownership and security audit events.

## 3. OAuth protocol profile

Implement authorization code grant with PKCE S256 as the only initial delegated-user grant.

Required protocol behavior and current implementation status:
- Authorization endpoint with strict client registration, exact redirect URI matching, response type `code`, state, PKCE S256, requested scopes and resource indicator.
- User authentication and explicit consent before issuing a code.
- Single-use authorization codes with short expiry; store only a cryptographic hash.
- Token endpoint validates client, redirect URI, code, PKCE verifier, expiry and one-time consumption atomically.
- Opaque high-entropy access tokens; store only a keyed/cryptographic hash, return the raw token once, and enforce expiry, revocation, audience and scopes on every request.
- Refresh tokens are rotated on every use. Reuse of a consumed refresh token revokes its token family.
- Token revocation endpoint and protected-resource metadata.
- Authorization-server metadata and protected-resource metadata advertise only implemented endpoints and supported capabilities.
- Public clients use `token_endpoint_auth_method=none` plus PKCE. Confidential clients use a supported client authentication method and store only a secret hash.
- No implicit grant, password grant, resource-owner password credentials, wildcard redirects, open redirectors or bearer tokens in URLs.

Do not add dynamic client registration in the first implementation. Client registration is an authenticated administrator operation until a reviewed registration/consent UX exists.

## 4. Resource and scope model

The MCP Server is the protected resource. Tokens must be bound to an exact resource audience, not merely to a client ID. Initial scope vocabulary:

- `browser.sessions.read`
- `browser.sessions.create`
- `browser.sessions.control`
- `browser.sessions.close`
- `browser.artifacts.read` (only when artifact APIs exist)

Scopes are checked at the MCP boundary and again by Gateway for every delegated operation. The Gateway must derive the effective user from the validated token, never from caller-supplied user IDs, session IDs alone, headers, or MCP tool arguments.

A token is valid only when all conditions hold: active user, active client, correct resource audience, unexpired token, not revoked, and required scope present.

## 5. User and browser-session isolation

- Every browser session is durably owned by one user in `browser_session_ownership`.
- Every session list/detail/action/close operation checks the authenticated owner and the requested scope.
- User A cannot infer User B's session existence from different error responses; use consistent not-found behavior for unauthorized ownership.
- Worker session IDs are opaque references, not authorization credentials.
- Worker restart reconciliation marks missing worker sessions closed; Gateway restart must not lose ownership records.
- Logout revokes the browser login session. OAuth access/refresh token revocation is explicit and separately auditable.
- Client consent is per user + client + scope set; revocation prevents future issuance and supports revoking existing grants/tokens.

## 6. Credential and secret handling

- Passwords: scrypt or Argon2id with per-password salt and explicit parameters; never reversible encryption or plaintext.
- Authorization codes, access tokens, refresh tokens, login session IDs and client secrets: high entropy; store only hashes (keyed hashes where operationally appropriate).
- Cookie signing and token-hash pepper values are independent secrets, supplied through environment/secret manager and never reused for Worker authentication.
- Secrets are never logged, placed in URLs, or included in browser artifacts.
- PostgreSQL is private to the control network, has a persistent volume, health checks and backup/restore procedure.

## 7. Persistence model

Migration `cloud/gateway/migrations/0001_identity_authorization.sql` establishes users, OAuth clients, consents, authorization codes, access/refresh tokens, login sessions, browser-session ownership and security audit events.

Implemented: PostgreSQL 16 deployment service, checksum-verified migration runner, transaction-safe bootstrap initialization, salted scrypt password hashes, opaque hashed login sessions, durable browser-session ownership and Gateway restart integration coverage. Resource-audience and confidential-client credential columns are present in migration 0002.\n\nNot yet implemented: OAuth protocol endpoints, transactional authorization-code/token repositories, backup/restore verification, complete user lifecycle management, role/permission policy and durable login-rate-limit state. A schema column alone does not mean its corresponding protocol behavior is implemented.

## 8. Implementation sequence and acceptance gates

1. **Persistence**: PostgreSQL service, migration runner, transaction-safe repositories, readiness/health checks, restart persistence tests.
2. **Identity**: bootstrap first administrator from one-time environment configuration; password hashing, login sessions, logout/revocation, user lifecycle and audit.
3. **OAuth AS**: metadata, authorization, consent, code+PKCE S256, token, refresh rotation, revocation and negative protocol tests.
4. **Resource authorization**: audience validation, scope policy, token introspection/internal validation, owner-scoped Gateway API.
5. **MCP Server**: independent package/image/release; protected resource metadata, bearer validation, scope mapping and Gateway delegation.
6. **Security verification**: cross-user/session isolation, cross-client denial, wrong-audience denial, code replay, PKCE downgrade, redirect mismatch, refresh reuse, revoked token, expiry, restart and concurrency tests.

No phase may be described as complete until its implementation and automated tests pass. Do not publish the MCP Server as multi-user capable before all six gates pass.
