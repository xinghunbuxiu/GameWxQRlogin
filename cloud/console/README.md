# GamePilot Cloud Console

React + Vite PC web console foundation.

## Local development

```bash
cd cloud/console
npm install
npm run dev
```

Vite listens on `127.0.0.1:4173`.

## Current scope

- Responsive PC/mobile layout.
- Android (Chromium / Pixel 7) and iPhone (WebKit / iPhone 13) profile selection.
- Session create/close controls, address bar, event timeline shell and session metadata.
- API client targets same-origin `/api/gamepilot`.

## Gateway is intentionally not included yet

The UI does not call the Worker directly and does not contain a Worker bearer token. A same-origin authenticated Backend-for-Frontend (BFF) must be implemented before the console can control a Worker.

Required BFF responsibilities:
- Authenticate the console user and enforce session ownership.
- Keep `GAMEPILOT_WORKER_TOKEN` server-side only.
- Proxy the worker's `/v1/sessions`, `/v1/sessions/{id}`, `/events`, `/actions`, and `/close` endpoints.
- Apply request size, rate, action and URL policy limits.
- Never trust a session ID supplied by a browser without checking ownership.

The viewport is currently a placeholder. Screenshot delivery / live view and artifact authorization are not implemented. Do not expose the worker directly to the public internet.
