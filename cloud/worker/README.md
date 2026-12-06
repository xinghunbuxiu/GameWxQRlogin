# GamePilot Playwright Worker (prototype)

This is Phase A/B scaffolding for the cloud-browser pivot.

## Requirements

- Node.js 22+
- Install the pinned package dependencies with `npm install`
- Install browser binaries with `npx playwright install chromium webkit`
- Set `GAMEPILOT_WORKER_TOKEN` to a long random secret before starting.

## Run

```sh
npm install
npx playwright install chromium webkit
GAMEPILOT_WORKER_TOKEN='replace-with-a-long-random-secret' npm run dev
```

The worker binds to loopback only. It exposes:

- `GET /health` — process health and Node version.
- `POST /v1/sessions` — authenticated JSON body `{"profile":"android"}` or `{"profile":"iphone"}`.
- `POST /v1/sessions/{uuid}/close` — authenticated session teardown and Trace finalization.

Android uses Playwright Chromium with the Pixel 7 descriptor. iPhone uses Playwright WebKit with the iPhone 13 descriptor. These are emulated browser contexts, not real devices or a real WeChat runtime.

## Deliberately not implemented yet

- Arbitrary URL navigation is disabled until the SSRF/egress policy is implemented and tested.
- There is no public worker listener, WebSocket, live video stream, user-facing artifact download or notification adapter.
- Trace files may contain page content and secrets. They are written to a private local artifact directory and must not be exposed until redaction and access control are implemented.
- BrowserContext isolation is not a security boundary against hostile browser exploits. Run workers as an unprivileged user inside an appropriately restricted container/VM with network egress controls.
- The in-memory session registry is prototype-only and does not survive worker restarts.

This worker is not production-ready.
