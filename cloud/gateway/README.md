# Lixh Browser Console Gateway

Node.js 22 same-origin BFF. The Gateway is the only component that stores the Worker bearer token and the authority for user identity and browser-session ownership.

## Required environment

- `LIXH_BROWSER_DATABASE_URL`: PostgreSQL connection string. Required at startup. The Gateway applies checksum-verified migrations under a PostgreSQL advisory lock.
- `LIXH_BROWSER_WORKER_TOKEN`: must match the Worker token.
- `LIXH_BROWSER_WORKER_URL`: defaults to `http://127.0.0.1:4318`.
- `LIXH_BROWSER_GATEWAY_HOST`: defaults to `127.0.0.1`.
- `LIXH_BROWSER_GATEWAY_PORT`: defaults to `4319`.
- `LIXH_BROWSER_COOKIE_SECURE=true`: required behind HTTPS in production; leave false only for local HTTP development.
- `LIXH_BROWSER_BOOTSTRAP_USERNAME`: initial administrator name; defaults to `admin`.
- `LIXH_BROWSER_BOOTSTRAP_PASSWORD`: initial administrator password (12-1024 characters), required only while the database has no users. Remove it after the first successful startup.

## Startup

Start PostgreSQL, Worker and Gateway as separate services. The Worker must remain on the private control network. Put the Console and Gateway behind the same-origin reverse proxy; route `/api/*` to the Gateway and other paths to the Console static site.

The first Gateway startup against an empty database creates the administrator with a per-user salted scrypt password hash. Initialization is protected by a PostgreSQL transaction-scoped advisory lock. Once any user exists, bootstrap credentials are ignored and are no longer required.

## Administrator API\n\n- `GET /api/admin/users`: list accounts and their status.\n- `POST /api/admin/users`: create a regular user with a username and initial password.\n- `PATCH /api/admin/users/:id/status`: activate, disable or lock a user. The last active administrator and the current administrator cannot be disabled through this endpoint.\n- These routes require the persisted `admin` role and same-origin checks for mutations. User creation and status changes are written to the security audit table.\n\n## Security properties

- Login sessions use 256-bit opaque random tokens. Only SHA-256 token hashes are stored in PostgreSQL.
- Passwords are stored as salted scrypt hashes; plaintext passwords are never persisted.
- Login sessions, user identities and browser-session ownership survive Gateway restarts.
- Session ownership is checked against the authenticated database user on every session-specific route.
- Logout revokes the database session immediately.
- Login and logout, plus state-changing browser API requests, require a same-origin request.
- Cookies are HttpOnly, SameSite=Strict, expiring, and Secure when HTTPS is enabled.
- Worker credentials are sent only from Gateway to Worker and are never returned to Console.
- Login failure throttling is currently in-memory and per remote IP; it resets on Gateway restart.

## Explicit limitations

- Worker browser processes are still in-memory. A Worker restart terminates browser sessions; the Gateway reconciles and closes stale ownership records when it next lists sessions.
- User lifecycle administration, roles, MFA, password reset, OAuth authorization endpoints, token issuance and delegated scopes are not implemented yet.
- The current bootstrap account is the first administrator, not a complete account-management workflow.

Do not expose the Worker or Gateway directly to the public internet. Deploy behind HTTPS and a trusted reverse proxy.
