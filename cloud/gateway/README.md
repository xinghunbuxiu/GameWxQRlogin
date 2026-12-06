# GamePilot Console Gateway

Node.js 22 same-origin BFF for the PC console. It is the only component that stores the Worker bearer token.

## Required environment

- `GAMEPILOT_CONSOLE_PASSWORD`: first-version single-admin password.
- `GAMEPILOT_COOKIE_SECRET`: long random secret (at least 32 random bytes).
- `GAMEPILOT_WORKER_TOKEN`: must match the Worker token.
- `GAMEPILOT_WORKER_URL`: defaults to `http://127.0.0.1:4318`.
- `GAMEPILOT_GATEWAY_HOST`: defaults to `127.0.0.1`.
- `GAMEPILOT_GATEWAY_PORT`: defaults to `4319`.
- `GAMEPILOT_COOKIE_SECURE=true`: required behind HTTPS in production; leave false only for local HTTP development.

Start Worker and Gateway as separate processes. The Worker must remain loopback-only. Put the console and gateway behind the same-origin reverse proxy; route `/api/*` to the gateway and other paths to the console static site.

## Security properties and limits

- Signed, HttpOnly, SameSite=Strict, expiring session cookie.
- Same-origin check for login, logout and all state-changing API requests.
- Worker bearer token is only sent by the gateway to the loopback Worker.
- Session ownership is checked for every session-specific route.
- Login failure throttling is in-memory and per remote IP.
- Gateway session ownership is currently in-memory. Restarting the gateway loses ownership records; the Worker itself also stores sessions in memory. This is a development MVP, not multi-user production infrastructure.
- Single shared administrator password; no user provisioning, MFA, password reset or durable identity store yet.
- Deploy only behind HTTPS and a trusted reverse proxy. Do not expose the Worker or gateway directly to the public internet.
