# GamePilot Web V1

Status: architecture baseline accepted; implementation is in progress.

## Product boundary

GamePilot Web is a general-purpose third-party website browser inside the existing GamePilot application. V1 does not implement game automation, game-account custody, password collection, cookie export/import, or a proxy that impersonates a user's browser.

The existing WeChat authorization callback path is out of scope and must remain unchanged. WeChat OAuth is an identity/authorization hand-off only. A third-party website establishes its own website session through its own supported login flow. Desktop WebView is not a WeChat client: it must not spoof the `MicroMessenger` user agent or fabricate `WeixinJSBridge` APIs. Pages that require the real WeChat container, native bridge, scan, payment, or share capabilities must be handed off to the official WeChat client or clearly report the limitation.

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
- Native OAuth callback validation state held in memory only (never OAuth codes or access tokens).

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
- Clearing a profile closes its WebView and removes the native profile through Tauri 2.13 `AppHandle::remove_profile`; this deletes the profile store rather than trying to selectively mutate page storage. Windows removal may need retries after WebView2 releases profile files. The clear-all action closes every GamePilot web window and removes all profiles. History is cleared separately; bookmarks are retained.
- Do not read, serialize, upload, or export third-party website cookies to the GamePilot cloud.

### OAuth and WeChat

- Preserve the existing WeChat callback implementation.
- Native WebView navigation observes HTTPS authorization-code requests and stores the expected HTTPS redirect URI and state in process memory, bound to the originating WebView window.
- Validate callback origin/path, fixed redirect query parameters, state and code presence before reporting the callback as valid. Attempts expire after ten minutes and are consumed once.
- Only a status event reaches React; the callback URL, state and authorization code are not copied into app events, logs or local storage.
- This validates callbacks that return into the same GamePilot WebView. OS deep links/universal links and external WeChat/system-browser return are not implemented yet.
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
| 1 | Address bar and navigation | URL validation; load/back/forward/reload; active site workspace tracking; native page-load synchronization | Implemented in code; runtime verification pending |
| 2 | Native page rendering and JavaScript | Native Tauri WebView; no iframe; JavaScript enabled by platform engine | Implemented in code; representative-site verification pending |
| 3 | Cookie / LocalStorage persistence | Origin-derived native profiles separate website stores; restart persistence and cross-site isolation tests | Implemented in code; Windows/macOS runtime verification pending |
| 4 | Website OAuth callback observation | Native WebView validates HTTPS authorization-code callback state and redirect target; website backend exchanges its own code; external app/system-browser callback remains pending | Partially implemented |
| 5 | Popups and external links | target=_blank requests are intercepted and confirmed; HTTP(S) popups reuse the opener profile; mailto/tel/weixin are confirmed before OS hand-off; unknown schemes blocked | Implemented in code; runtime verification pending |
| 6 | Upload and download | Native WebView file-input chooser; downloads saved to the OS Downloads directory with sanitized filenames and completion/failure events | Downloads implemented; upload and runtime verification pending |
| 7 | Bookmarks and history | Local persistence; credential URL sanitization; private-session support remains pending | Partially implemented |
| 8 | Site isolation and clearing | Per-origin native profiles on supported desktop engines; delete one profile or all profiles and clear local history | Implemented in code; Windows/macOS runtime verification pending |
| 9 | Web sharing | Sanitized URL copied to clipboard; native share sheet | Clipboard sharing implemented; native share sheet pending |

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

## Desktop website data management

- `clear_browser_profile(origin)` closes the matching origin-derived WebView window and removes its native profile. It removes cookies, local/session storage, IndexedDB, HTTP cache and service-worker data as part of the profile deletion.
- `clear_all_browser_profiles()` closes all GamePilot web windows, enumerates native profiles with Tauri 2.13 and removes each profile. Local history and profile metadata are cleared by the UI; bookmarks are intentionally retained.
- Windows WebView2 releases profile files asynchronously. The native command retries profile removal and reports failure rather than claiming success when deletion remains blocked.
- This is currently implemented for Windows and macOS. Unsupported platforms return an explicit error; they do not silently claim that data was removed.

## WeChat client compatibility boundary

- Desktop WebView can run ordinary H5, JavaScript, cookies and website-owned OAuth redirects.
- It is not a WeChat embedded browser and does not expose WeChat's native `WeixinJSBridge`. Changing the User-Agent alone cannot implement WeChat scan, payment, share, mini-program, or other native bridge capabilities.
- Do not inject a fake bridge or append `MicroMessenger` to the User-Agent. Such spoofing can break login/payment flows and misrepresent the security context.
- When a website explicitly requires the real WeChat client, GamePilot must report that the current desktop WebView cannot provide that capability. A future, explicit hand-off may be added only after the registered authorization callback and return-to-browser flow are implemented; copying a URL and launching WeChat is not treated as a completed authorization flow.
- Acceptance tests must include: plain H5 inside GamePilot, website OAuth round-trip inside GamePilot, a page that checks `MicroMessenger`, and a page that calls `WeixinJSBridge`. The latter two must not be reported as supported unless launched inside the genuine WeChat client.
## Desktop popup, external-link and download handling

- Every desktop WebView intercepts `window.open` / target-blank requests and denies the native default popup. The request is sent to the GamePilot control console; the user confirms before a new WebView window is created.
- Confirmed HTTP(S) popups use the opener site's native profile identifier, preserving that site's cookie/session context while using a separate popup window label. Clearing a site closes its main window and all popup windows associated with that profile.
- Same-window navigation to non-HTTP(S) schemes is blocked in the WebView and reported to the console. Only `mailto:`, `tel:`, and the official `weixin:` scheme can be handed to the OS, and only after explicit user confirmation. Other custom schemes are rejected.
- Downloads are assigned to the operating system Downloads directory. The destination filename is reduced to ASCII letters, digits, dot, dash and underscore, with a timestamp prefix to avoid collisions. Start and completion/failure events are surfaced to the console. The user must still verify that the file itself is trustworthy before opening it.
- HTML file input selection is left to the native WebView engine's platform file chooser; no arbitrary filesystem path is exposed to page JavaScript. This behavior still requires real Windows/macOS verification.
- Tauri's synchronous new-window callback only emits a request and returns Deny. Actual popup creation runs through an async command to avoid the documented Windows WebView2 synchronous-handler deadlock.

## Desktop icon generation

The source image is `desktop/src-tauri/icons/icon.png`. Generate platform-specific icon assets before local packaging with:

```bash
cd desktop
npm install
npm run icons
```

The Windows CI job runs the same Tauri icon generator before `cargo check`, because the Windows resource compiler requires `src-tauri/icons/icon.ico`.


## Native WebView OAuth callback observation

- Authorization-code navigations are observed in the native WebView navigation callback. GamePilot records the expected HTTPS `redirect_uri` and `state` in process memory, bound to the originating WebView window label.
- A callback is accepted only when HTTPS origin and path match, all fixed query parameters from the registered redirect URI match exactly once, the callback contains exactly one matching `state`, and exactly one authorization `code` is present. Provider errors, mismatched state, duplicate security parameters, and expired attempts are rejected. Attempts expire after ten minutes and are consumed once.
- The OAuth result event sent to React contains only a status value. The separate page-load event exposes a sanitized display URL with code/state/token-like parameters, credentials and fragments removed. The observer does not persist or log the raw callback URL or authorization code.
- A validated callback is still loaded by the website in its own WebView. The website remains responsible for exchanging its authorization code with its own backend and establishing its own session.
- Same-WebView website callbacks are supported by the observer. A desktop `gamepilot://oauth/return` deep-link receiver is now registered and validates a state-bound opaque handoff ticket while the originating app process is still running. It rejects raw authorization-code/access-token parameters and emits only a status event. The website backend handoff exchange and cookie/session establishment are not implemented yet. Cold-start recovery is also not implemented because the pending state is currently process-memory-only.
- Desktop deep links are configured statically. Windows/Linux use the Tauri single-instance integration to forward the URL argument to the existing process; macOS uses the deep-link plugin event. The handler validates the exact scheme, host, path, query cardinality, state and ticket length before consuming the pending attempt. It never logs or emits the opaque ticket.
- Android App Links and iOS Universal Links are not configured yet. They require a verified website association (`assetlinks.json` / `apple-app-site-association`) and platform signing identifiers. This work also does not emulate WeChat JS Bridge / mini-program capabilities.


## Desktop OAuth deep-link receiver (foundation)

- The desktop bundle statically registers the `gamepilot://` URI scheme using Tauri's deep-link plugin.
- Windows and Linux deliver deep links through a second process invocation. The single-instance plugin is registered first and forwards the arguments to the existing process; the handler accepts only the configured `gamepilot://oauth/return` route.
- macOS receives deep links through the native plugin event. Startup URLs are also inspected.
- The callback contract is deliberately **not** an OAuth authorization-code callback. It accepts only an opaque website-issued `handoff` ticket and the original `state`; raw `code`, `access_token`, duplicate parameters, wrong scheme/host/path, fragments, and malformed tickets are rejected.
- The pending state is held in native process memory, bound to the originating browser workspace, expires after ten minutes, and is consumed once. Therefore this first receiver supports a return while GamePilot remains running; cold-start recovery needs a server-backed pending transaction or a secure persistence design.
- On acceptance, React receives only `handoff_received` and the originating browser label. The ticket is discarded by the current receiver. No website session is created yet.
- **Next required integration:** define a website backend contract that redeems the opaque handoff ticket and establishes the session in the correct GamePilot WebView without exposing the ticket to React, logs, history, or browser URL state. Do not claim external OAuth/WeChat login is complete until this server-side contract and end-to-end tests exist.
- Android App Links and iOS Universal Links remain separate platform work. Their HTTPS domain association files and release signing identities must be supplied before enabling them.

## Website-owned external authorization handoff contract (design gate)

External system-browser / WeChat authorization is supported only for a website that explicitly implements this contract. A generic website that has no GamePilot return integration continues to use its own in-WebView login or its official app; GamePilot must not infer or synthesize an integration from a redirect URL.

### Trust and transaction creation

- A site integration must be explicitly configured for the normalized website origin. The integration record supplies the exact HTTPS backend exchange endpoint and the allowed website origin. Neither endpoint nor origin may be taken from the incoming deep link.
- The website backend owns the provider OAuth flow, validates the provider response, exchanges the provider code, and establishes the website-side authenticated identity. GamePilot never receives the provider authorization code or provider access/refresh tokens.
- Before leaving the GamePilot WebView, native code creates a cryptographically random transaction identifier and state, binds both to the originating browser workspace and configured integration, and applies a ten-minute maximum local lifetime. State is single-use.
- After the website backend has completed its own login, it creates an opaque, cryptographically random handoff ticket. The server stores only a hash of the ticket and binds it to the website user/session, configured integration audience, exact website origin, transaction/state, expiry (recommended no more than 60 seconds), and one-time-use status. A ticket is not a provider OAuth code and must not be a reusable website session credential.

### Native redemption and WebView session establishment

- The gamepilot://oauth/return callback remains a transport signal only. The native handler validates the registered route, exact pending state, transaction and ticket shape; it must never trust a callback-supplied API endpoint, origin, redirect URL, or cookie.
- Native redemption must use HTTPS to the exact exchange endpoint from the previously approved site integration. The request must be bound to the pending transaction and integration audience. The server atomically consumes the ticket; replay, expiry, wrong origin, wrong integration, wrong state, or wrong transaction must fail.
- The exchange response must not contain provider tokens or a general-purpose cookie export. The only permitted outcome is a narrowly scoped, short-lived, one-time website session-establishment challenge.
- Native code submits that challenge to the exact configured same-origin HTTPS bootstrap endpoint using a dedicated native HTTP client with redirects disabled and no ambient cookie jar. The challenge must never enter the WebView, page JavaScript, React state, URL/history, analytics, logs, or app storage.
- The website backend atomically consumes the challenge and returns the newly issued session cookie(s) only through individual Set-Cookie response headers. It must not return cookie values in JSON/body, redirect, or set cookies for parent/sibling domains.
- Native code validates cookie scope and attributes (exact host, HttpOnly, Secure, explicit Path, bounded expiry, SameSite policy, no unexpected duplicates/attributes), then installs only those server-issued cookies into the original WebView's native cookie store/profile pinned by the transaction. This is not export/copy of existing browser cookies. If the platform cannot preserve the cookie attributes and original-profile isolation, handoff is unsupported there.
- The original WebView is selected by the native transaction binding, not by a label supplied by the callback. The website must invalidate the challenge after one use. The original WebView then loads a clean same-origin URL and the website confirms its own authenticated session server-side.
- Never fall back to JavaScript fetch/forms, existing-cookie export/import, tokens in localStorage, or secrets in URLs.

### Required failure behavior and audit data

- A callback only emits handoff_received after local validation. It is not a login-success event. A separate session_established status may be emitted only after the originating WebView confirms the clean same-site completion and the website backend's one-time challenge has been consumed.
- All failures are terminal for that transaction and clear its pending state. A new attempt requires a new user-initiated authorization.
- Logs may contain a random internal transaction identifier, integration identifier, coarse status and timestamp only. Never log state, handoff ticket, challenge, provider code, cookie, or full callback URL.
- Required tests: wrong integration/audience, wrong origin, wrong state, wrong transaction, expired ticket, replay, concurrent redemption race, challenge replay, cookie flags, clean redirect, WebView workspace binding, app restart, and no-secret-in-URL/history/log assertions.

### Current implementation gap

The current receiver consumes the local pending state and discards the ticket. It does not perform native HTTPS redemption, native challenge POST, native cookie-store installation, or website session verification. The above is a contract and security gate, not a claim that those features exist. See `GAMEPILOT-NATIVE-SESSION-POST-ADAPTERS.md` for the platform API assessment and required acceptance tests. Before implementation, a concrete cooperating test website/backend must be added; otherwise there is no trustworthy endpoint to call.


## Progress update — 2026-12-06

### Website handoff implementation checklist

| Task | Status | Evidence / remaining gate |
| --- | --- | --- |
| Native pending transaction and one-shot ticket capture | Implemented | Ticket remains in Rust process memory and is consumed once |
| Closed Exchange request/response contract | Implemented | Strict schema, audience/origin/state/expiry/challenge validation |
| Bounded native HTTPS Exchange transport | Implemented | HTTPS-only, DNS validation/pinning, no redirects/proxy/cookie jar, bounded body |
| Strict bodyless Bootstrap transport | Implemented | Requires HTTP 204, empty body and 1–8 separate Set-Cookie headers |
| Cookie attribute validation | Implemented | Host-only header form, Secure, HttpOnly, explicit Path, bounded Max-Age, SameSite Lax/Strict |
| Bootstrap endpoint exact-Origin validation | Implemented | HTTPS scheme, exact scheme/host/effective port, no credentials/query/fragment, explicit path |
| Preserve host-only metadata in validated model | Implemented | Exact host plus host_only=true retained in native memory |
| Windows cookie installation | Blocked | Wry does not expose host-only flag; exact-host domain mapping still requires WebView2 runtime tests |
| macOS cookie installation | Blocked | Apple docs describe exact-host behavior for a domain without leading dot; Wry currently passes empty domain; low-level mapping and runtime tests still required |
| Per-site cookie profile installation | Not implemented | Must install only into transaction-bound originating WebView profile |
| Clean same-origin server-side session verification | Not implemented | No cooperating test website/backend yet |
| Production redemption coordinator | Not implemented | Do not connect ticket consumption to cookie installation before adapter acceptance |
| session_established event | Not implemented | Must remain impossible before server-side verification |

Current CI is running against the latest branch head. Do not treat queued or in-progress jobs as passing. PR #2 remains Draft and must not be merged.
