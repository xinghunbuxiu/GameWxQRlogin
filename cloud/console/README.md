# Lixh Browser Cloud Console

React + Vite PC web console.

## Local development

Start the Worker with its own token, then start the gateway with the same token and local secrets:

```bash
cd cloud/gateway
cp .env.example .env
# Fill the required secrets; export them into the process environment.
npm start
```

In another terminal:

```bash
cd cloud/console
npm install
npm run dev
```

Vite listens on `127.0.0.1:4173` and proxies `/api` to the gateway at `127.0.0.1:4319`.

## Current scope

- Responsive Android (Chromium / Pixel 7) and iPhone (WebKit / iPhone 13) profile selection.
- Administrator login via HttpOnly signed cookie.
- Session create/close, navigation and event list routed through the same-origin gateway.
- Browser tab strip with popup discovery, new-tab, activate and close controls; five-tab session limit.
- Browser UI never receives the Worker bearer token.
- Viewport displays the current browser page through authenticated JPEG screenshot polling every 1.5 seconds. This is periodic image refresh, not a video stream or WebRTC.
- Structured actions: CSS-selector click/fill/type/scroll/wait/select, allowlisted keyboard presses, viewport-coordinate clicks, mouse drags, bounded horizontal/vertical wheel scrolling, and browser back/forward history controls. Arbitrary JavaScript and shell execution are not exposed.
- Screenshot failures display an in-viewport warning while the polling loop retries.

See `cloud/gateway/README.md` for required secrets, reverse-proxy setup and security limitations. The first version uses one administrator password and in-memory session ownership; it is not yet a multi-user production service.
