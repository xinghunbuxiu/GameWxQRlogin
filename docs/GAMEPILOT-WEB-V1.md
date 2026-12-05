# GamePilot Web V1

Status: architecture baseline accepted; implementation is in progress.

## Product boundary

GamePilot Web is a general-purpose third-party website browser inside the existing GamePilot application. V1 does not implement game automation, game-account custody, password collection, cookie export/import, or a proxy that impersonates a user's browser.

The existing WeChat authorization callback path is out of scope and must remain unchanged. WeChat OAuth is an identity/authorization hand-off only. A third-party website establishes its own website session through its own supported login flow.

## Existing repository baseline

- Repository: xinghunbuxiu/GameWxQRlogin
- Base branch: feature/gamepilot-cloud-remote-mvp
- Desktop: Tauri 2 + React + TypeScript + Rust
- Android: Kotlin Helper
- iOS: existing native scaffold
- Existing remote-control and owner-approval flows must not regress.

## Architecture

### Shared TypeScript domain layer

- Browser navigation policy and URL validation.
- Bookmark and history records.
- Site profile metadata and stable origin keys.
- Share payload creation.
- OAuth hand-off state metadata (never OAuth codes or access tokens).

### Native browser runtime adapters

The actual page renderer must be a native platform WebView, not an iframe.

| Platform | Runtime | Persistent website data |
| --- | --- | --- |
| Desktop | Tauri native WebView (WebView2 / WKWebView / WebKitGTK) | Origin-derived profile identifier on Windows (WebView2 Runtime 101+) and macOS (14+); Linux profile isolation is not provided by Tauri's current API |
| Android | Android WebView | Dedicated WebView data directory suffix per profile, plus native CookieManager controls |
| iOS | WKWebView | Separate WKWebsiteDataStore per profile; non-persistent store for private sessions |

The adapter contract must expose: create/load/navigate/back/forward/reload, popup request handling, external URL hand-off, upload/download delegates, clear website data, and lifecycle disposal.

Do not claim identical cookie behavior across engines. Document platform limitations and test each target separately.

### Site session isolation

- V1 desktop profile key is the normalized starting origin (scheme + host + effective port), not a user-supplied label. The key is SHA-256-derived into a stable 16-byte native profile identifier; each origin opens/reuses its own native window. Navigation within that window remains in the same site workspace so OAuth and related-site redirects can complete.
- Never share a website data store across different origins by default.
- Private sessions use non-persistent stores and are not written to history.
- Clearing a profile removes cookies, local storage, IndexedDB, cache and service-worker data where the native engine exposes those controls.
- Do not read, serialize, upload, or export third-party website cookies to the GamePilot cloud.

### OAuth and WeChat

- Preserve the existing WeChat callback implementation.
- OAuth state is random, short-lived, single-use, and bound to the initiating browser tab and redirect URI.
- Validate callback scheme/host/path and state before accepting a callback.
- Never persist authorization codes, access tokens, refresh tokens, or URL fragments in browser history.
- If a provider requires its official system-browser or app-based authorization flow, hand off to that flow and return through the registered callback; do not force the flow into an embedded WebView.
- Third-party websites remain responsible for their own OAuth integration and cookie session.

### New windows and external links

- Same-origin target=_blank may create a new in-app tab.
- HTTP(S) links remain in the browser unless policy or provider requirements require hand-off.
- tel:, mailto: and registered app links are delegated to the OS after user action.
- javascript:, data:, file: and unknown custom schemes are rejected.
- Popup windows inherit the opener profile only when the opener relationship is permitted; otherwise create a fresh isolated profile.

### Upload and download

- Use native file chooser APIs for upload; never expose arbitrary filesystem paths to page JavaScript.
- Download requests require a destination chosen by the user or an explicit configured download directory.
- Validate content disposition and destination; avoid automatic execution of downloaded files.
- Surface progress, cancellation, failure and completion.

### Sharing

- Share a canonical HTTP(S) URL and optional page title only.
- Do not share cookies, OAuth callback parameters, browser profile identifiers, or local filesystem paths.
- Strip known credential-like query parameters and fragments before creating a share payload.

## V1 implementation sequence

| # | Capability | Acceptance criteria | Status |
| --- | --- | --- | --- |
| 1 | Address bar and navigation | URL validation; load/back/forward/reload; loading/error state; controls target the active origin window | In progress |
| 2 | Native page rendering and JavaScript | Native WebView; no iframe; test representative modern sites | Pending |
| 3 | Cookie / LocalStorage persistence | Same profile survives restart; different profiles do not share state | Pending |
| 4 | WeChat OAuth hand-off and callback | Existing callback unchanged; state validation; return-to-tab | Pending |
| 5 | Popups and external links | target=_blank, HTTP(S), mailto/tel and unsupported schemes handled | Pending |
| 6 | Upload and download | Native chooser, progress, cancellation and destination validation | Pending |
| 7 | Bookmarks and history | Local persistence; private sessions excluded; credential URL sanitization | In progress |
| 8 | Site isolation and clearing | Per-origin native profiles on supported desktop engines; clear cookies/storage/cache/service workers | In progress |
| 9 | Web sharing | Native share sheet; sanitized URL/title only | Pending |

## Test matrix

- Desktop: macOS WKWebView, Windows WebView2, Linux WebKitGTK where supported.
- Android: current supported Android WebView and file chooser/download callbacks.
- iOS: WKWebView with persistent and non-persistent website data stores.
- Website fixtures: plain HTML/JS, SPA with client-side routing, localStorage + IndexedDB, OAuth redirect/callback, target=_blank, file upload, downloadable file, service worker, third-party cookie restricted site.
- Security: reject unsafe schemes, validate OAuth state, ensure origin profile separation, ensure clear-profile removes all available website data, ensure no credentials enter history/share payload.

## Non-goals for V1

- Game automation or remote input.
- Synchronizing third-party cookies between devices.
- Extracting or copying WeChat credentials.
- Bypassing website anti-automation, CSP, X-Frame-Options, login controls or platform restrictions.
- Claiming full Chrome parity across WebView engines.


## Desktop profile isolation constraints

Tauri's native profile identifier is used for Windows WebView2 Runtime 101+ and macOS 14+. Linux and Android do not support this Tauri profile API. iOS supports WebKit profile identifiers on iOS 17+ but requires a dedicated native WKWebView adapter; it is not covered by the desktop command. On unsupported desktop engines, V1 must display isolation as unavailable rather than silently claiming per-origin separation.

The first implementation opens one native window per normalized starting origin. A site may navigate within that window to its identity provider or related origins and remains in the same site workspace. Opening a different origin from the GamePilot address bar creates/reuses a different profile window.
