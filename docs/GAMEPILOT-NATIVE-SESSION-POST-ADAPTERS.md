# GamePilot native session bootstrap and cookie-store adapters

Status: native pending-transaction binding implemented as a baseline; website ticket redemption and native cookie/session adapters remain unimplemented.

## Decision

Do **not** submit the one-time bootstrap challenge as a WebView top-level POST.

The preferred design is a native-to-server exchange followed by native installation of the server-issued session cookie into the exact originating WebView's cookie store:

1. The native process POSTs the one-time challenge to the configured same-origin HTTPS bootstrap endpoint using a dedicated HTTP client with redirects disabled and no cookie jar.
2. The website atomically consumes the challenge and responds with one or more `Set-Cookie` headers. The response body must contain no credential.
3. Native code validates every cookie attribute and installs the cookie(s) into the pinned originating WebView's native cookie store.
4. Native code navigates the original WebView to a clean same-origin URL. The website validates its own session cookie and renders the authenticated state.

This is **not copying or exporting an existing browser cookie**. The website issues a new session cookie in an HTTPS response, and GamePilot passes that server-issued cookie directly from native memory to the original WebView's native cookie API. The cookie value must never enter React, page JavaScript, Tauri events, logs, telemetry, URL/history, or app storage.

This avoids placing the challenge in WebView navigation history and avoids exposing it to page JavaScript. It also avoids WebView2's POST-history replay problem. It is still security-sensitive native credential handling and must not be enabled until cookie attributes, WebView profile scope, and end-to-end server validation pass platform tests.

## Why the original WebView POST is rejected

- Tauri's portable navigation API navigates to a URL; it does not provide a portable top-level POST-with-body operation.
- WebView2 documents that a request created for POST navigation is stored with the navigation history entry and can be replayed by back/forward. This conflicts with the requirement that the challenge not enter browser history.
- A one-time challenge prevents successful replay at the server, but does not prevent the request body from being retained in history.
- Do not work around this with JavaScript fetch, hidden forms, query parameters, Authorization headers, cookie copying, or localStorage tokens.

## Native cookie-store API capability

| Platform | Native cookie-store API | Assessment |
| --- | --- | --- |
| Windows / WebView2 | `ICoreWebView2CookieManager.CreateCookie` + `AddOrUpdateCookie`; cookie supports HttpOnly, Secure and SameSite properties | API exists and affects the WebView2 profile. Must verify exact host-only/domain semantics, HttpOnly, Secure, SameSite and profile isolation. Use the original WebView's profile only. |
| macOS / WKWebView | `WKWebsiteDataStore.httpCookieStore.setCookie` | API adds a cookie to the data store associated with the WKWebView. Must use the original WebView's exact `WKWebsiteDataStore`; verify all attributes and persistence. |
| iOS / WKWebView | `WKWebsiteDataStore.httpCookieStore.setCookie` | Native API exists. iOS Helper is not implemented in this desktop branch; requires a separate adapter and device tests. |
| Android / Android WebView | `CookieManager.getInstance().setCookie(url, setCookieHeader, callback)` | API exists, but Android's CookieManager is process-wide. Must prove the app's WebView data-directory/profile isolation model before enabling this for multiple site profiles. Wry's generic `WebView::set_cookie` is documented as unsupported on Android; use the native Android API only. |
| Linux / WebKitGTK | Wry `WebView::set_cookie` / WebKitGTK cookie manager | Candidate exists through the Wry API; must test WebKitGTK version support, cookie flags and exact originating WebView context. |

Relevant API references:
- Tauri Rust Webview cookie methods: https://docs.rs/tauri/latest/tauri/webview/struct.Webview.html
- Tauri platform WebView handle: https://v3.tauri.app/develop/webview-runtime/
- Wry WebView cookie methods and Android limitation: https://docs.rs/wry/latest/wry/struct.WebView.html
- WebView2 cookie manager: https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2cookiemanager
- WebView2 cookie attributes: https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2cookie
- WKHTTPCookieStore: https://developer.apple.com/documentation/webkit/wkhttpcookiestore
- Android CookieManager: https://developer.android.com/reference/android/webkit/CookieManager

## Additional platform documentation findings (2026-12-06)

The platform documentation narrows the host-only question, but does not eliminate the need for runtime tests:

- Microsoft documents that WebView2 cookie Domain values such as `.bing.com`, `bing.com`, and `www.bing.com` are treated as different domain values. The API exposes Domain but no host-only setter/property. `AddOrUpdateCookie` fails if Domain is not specified. References:
  - https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2cookie
  - https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2cookiemanager
- Apple documents that an `HTTPCookie.domain` value without a leading dot is sent only to the exact host, while a leading dot permits other hosts in that domain. WKHTTPCookieStore is the cookie store associated with a particular WKWebView's WKWebsiteDataStore. References:
  - https://developer.apple.com/documentation/foundation/httpcookie/domain
  - https://developer.apple.com/documentation/webkit/wkhttpcookiestore

Potential adapter mapping to validate:
- Windows: create the cookie with the exact registered host (no leading dot), then verify the browser sends it to that host and does not send it to any child or parent host. WebView2 does not expose a separate IsHostOnly bit, so a source-level property readback is insufficient.
- macOS: create the NSHTTPCookie with the exact host and no leading dot, then verify exact-host-only behavior through WKHTTPCookieStore and actual HTTP requests. Do not pass an empty Domain.
- Both platforms: use the original site's isolated WebView profile/data store. WebView2 explicitly scopes cookie changes to the profile, so sharing a profile across sites would violate the isolation requirement.

Do not mark either adapter production-ready based only on these API descriptions. Required runtime test matrix remains: exact host receives cookie; parent and child sibling hosts do not; secure/HttpOnly/SameSite/path/max-age survive; profile B cannot observe profile A; delete/rollback succeeds. Until these pass on supported OS versions, the production coordinator must remain disconnected and must not emit `session_established`.

## Required native flow

1. The user starts authorization from a known GamePilot site workspace.
2. Native code observes an HTTPS OAuth authorization navigation in a registered site profile. It resolves the website callback Origin from the authorization request's `redirect_uri`, then snapshots the integration ID/version, normalized Origin, exact exchange/bootstrap endpoints, WebView label and origin-derived profile key into a process-memory pending transaction. The app never accepts these values from React or from the deep link.
3. The system browser / genuine WeChat client performs the provider flow. The cooperating website backend completes provider validation.
4. The app receives only the opaque website handoff ticket and state. It validates the deep-link shape, matches exactly one pending transaction, checks expiry, re-resolves the integration and compares ID/version/Origin/endpoints/profile binding, then atomically consumes the local transaction. The website callback may have completed in the GamePilot WebView, a system browser, or the genuine WeChat client; the website-issued one-time ticket is the authority for backend redemption.
5. Native code redeems the ticket over HTTPS against the previously configured exact exchange endpoint. It validates TLS, response size/content type/schema, integration audience, origin, transaction, expiry and one-time semantics. Redirects are disabled. DNS resolution and every connection target must be checked against loopback, private, link-local, reserved and otherwise non-public address ranges to prevent SSRF/DNS rebinding.
6. The exchange returns only a narrowly scoped, short-lived, one-time bootstrap challenge. It must not return a provider token, general-purpose access token, or session cookie at this stage.
7. Native code POSTs the challenge to the exact same-origin bootstrap endpoint using its own HTTPS client. The request has no ambient cookies, no redirects, a strict timeout and a small body/response limit. The challenge remains in native memory only.
8. The website atomically consumes the challenge and returns session cookie(s) only through separate `Set-Cookie` response headers. The endpoint must not return a cookie in JSON/body, must not redirect, and must not set cookies for parent/sibling domains.
9. Native code parses each `Set-Cookie` header separately and rejects the response unless every accepted session cookie:
   - belongs to the exact configured origin host; no parent-domain or sibling-domain cookies;
   - is Secure and HttpOnly;
   - has an explicit Path and bounded expiry/session lifetime;
   - uses SameSite=Lax or Strict unless a documented first-party requirement proves otherwise;
   - has no unexpected attributes or duplicate/conflicting cookie names;
   - preserves host-only semantics where the server issued a host-only cookie;
   - is not a partitioned or third-party cookie.
10. Native code installs the server-issued cookie(s) through the cookie API of the pinned original WebView and its existing profile/data store. It must not enumerate, export, copy or replace unrelated cookies.
11. Native code clears challenge and cookie-value buffers from transient application state as far as the platform/runtime permits, then navigates the original WebView to a clean same-origin URL with no ticket/challenge/state/code in it.
12. The cooperating website confirms the authenticated session through its normal server-backed page flow. The app must not emit `session_established` merely because cookie installation returned success; it must wait for the site-side authenticated result.
13. Any failure invalidates the transaction, discards response credentials, emits a coarse failure status and requires a new user-initiated authorization.

## Native integration configuration trust boundary

The approved integration registry is now stored by Rust in the Tauri application config directory. React no longer uses localStorage as the source of truth.

Before enabling ticket redemption:
- Native redemption accepts only an integration ID and transaction ID; it must resolve the origin, exchange endpoint and bootstrap endpoint from the Rust-owned record.
- Never accept an arbitrary endpoint, origin, redirect URL, cookie domain or WebView label from React or from the deep-link callback.
- Revalidate HTTPS, normalized origin, endpoint path, public DNS/IP policy and origin binding in Rust immediately before each request. The current hostname syntax checks are not a complete DNS/IP or SSRF defense.
- Bind the pending transaction to the originating WebView label, origin-derived profile key and the integration record's ID, version, normalized Origin, and exact endpoint strings.
- Re-resolve the current Rust-owned registry record on observed callback navigation and again when consuming the deep link. Any edit/delete invalidates the pending transaction.
- The current profile binding is a native label/profile-key check. It is not proof that every platform provides isolated storage; actual cookie-store installation must still pin and test the real native WebView data store.

## Cookie scope and profile isolation rules

- Use only the original WebView handle and its existing website data store/profile.
- Never write the cookie into the desktop app's own WebView, system browser, or a different site's profile.
- Do not call `DeleteAllCookies`; only add the explicitly returned session cookie(s).
- Do not read existing cookies to build the new session.
- Cookie API success is not proof that the website accepts the cookie. A real same-origin server check is mandatory.
- If the native API cannot preserve HttpOnly, Secure, SameSite, host-only/domain, path and expiry semantics, that platform reports `unsupported`.
- If Android's process-wide CookieManager cannot be reconciled with the required per-site profile isolation, Android must use a different isolated process/profile design or report unsupported.
- Do not claim that a generic cross-platform wrapper guarantees identical cookie behavior; each engine needs independent acceptance tests.

## Required security and integration tests

- Challenge is never present in WebView history, JS-visible globals, DOM, React events, logs, telemetry, URL, app storage or analytics.
- The native bootstrap request has no ambient Cookie header and does not follow redirects.
- Expired, replayed, wrong-origin, wrong-audience, wrong-transaction and concurrently redeemed challenges are rejected server-side.
- Multiple Set-Cookie headers are parsed independently; comma-combined headers are not accepted as a substitute.
- Invalid Domain, Path, HttpOnly, Secure, SameSite, expiry, prefix, duplicate-name or oversized cookie attributes cause fail-closed behavior.
- Cookie is installed only into the pinned original WebView profile and is not visible to page JavaScript (`document.cookie` must not contain it).
- An authenticated same-origin server request from the original WebView succeeds after installation.
- Other site profiles remain unauthenticated; unrelated cookies remain unchanged.
- Back, forward, reload, duplicate deep link, app restart and WebView close during the flow fail closed.
- Cookie values and challenge bytes never appear in logs, crash reports, telemetry or UI error strings.

## Current implementation status

The GamePilot desktop integration registry stores endpoint configuration in Rust-owned application config storage, with native validation and per-record versions. The deep-link receiver still validates and discards the opaque ticket. A Rust-only `native_session` module now defines strict exchange-response validation and parses bounded, host-only `Set-Cookie` headers into validated cookie records. It rejects mismatched audience/origin/state, expired or overlong challenges, Domain cookies, missing Secure/HttpOnly/Path/Max-Age/SameSite attributes, duplicate names/attributes, unsupported extensions, and excessive lifetimes. These are validation primitives only: native HTTPS ticket redemption, native challenge POST, native cookie-store installation, server-backed session verification and actual website session establishment are not implemented. This document records the preferred architecture and a security gate; it is not a feature-completion claim.

## Native response validation primitives (implemented baseline)

`desktop/src-tauri/src/native_session.rs` contains pure Rust validators intended to run before any credential reaches a WebView cookie API:

- Exchange response schema is closed (`deny_unknown_fields`) and checks protocol version, integration audience, exact origin, constant-time state match, challenge token format, and a maximum 120-second expiry window.
- Response-size constants are defined for exchange and bootstrap responses; the eventual transport must enforce these limits while streaming bytes, before deserialization.
- Set-Cookie headers are handled as separate header values, capped at 8 headers and 4 KiB each. The parser requires host-only semantics (rejects `Domain`), `Secure`, `HttpOnly`, explicit `Path`, bounded positive `Max-Age` (30 days maximum), and `SameSite=Lax` or `Strict`.
- Duplicate cookie names/attributes, malformed values, `Expires`, `Partitioned`, unknown attributes and unsupported cookie extensions fail closed.
- The parser returns native Rust records only; no Tauri command exposes cookie values to React.

The same module now also provides a deny-by-default IP policy for the future pinned transport: it rejects private, loopback, link-local, shared-address, documentation, benchmarking, multicast, reserved, IPv6 ULA, IPv6 link-local, transition and special-purpose ranges. `validate_dns_answers` rejects an empty answer set and rejects the entire set if any resolved address is non-public; it deduplicates accepted public addresses. This prevents selecting a public address from a mixed public/private DNS response. The helper is unit-tested but is not yet wired to a resolver or HTTP client.

These validators do not perform DNS resolution, HTTP requests, response-header extraction, cookie installation or authenticated-session verification. They must be connected only after the pinned HTTPS transport and per-platform native cookie-store adapters are implemented and tested.
## Rust-owned site integration registry (implemented baseline)

The desktop prototype no longer treats React localStorage as the source of truth for site integration records.

- Rust commands: `list_site_integrations`, `save_site_integration`, and `delete_site_integration`.
- Storage: the Tauri application config directory, in `site-integrations.json`.
- The frontend passes only the fields being registered and receives the resulting public configuration records. It does not supply a WebView label, cookie domain, redirect target, or arbitrary runtime transaction identifier.
- Rust re-parses and normalizes every record when loading it, and re-validates every save. Corrupt, oversized, malformed, or over-limit registries fail closed rather than being silently overwritten.
- Each record has a monotonically increasing `version`; editing the endpoints increments it. Pending transactions capture the version and reject callback/handoff consumption if the current record version differs.
- Current validation requires HTTPS, no URL credentials/query/fragment, public-looking DNS hostnames (no IP literals or local/reserved suffixes), a non-root exchange path, and a same-origin non-root bootstrap path.
- The registry is capped at 100 records and 256 KiB. Writes use a completed temporary file and replacement/rollback handling for Windows.

This is a trust-boundary improvement, not a complete SSRF defense. DNS resolution, rebinding, address pinning, redirect policy, TLS validation, request timeouts, response bounds, and endpoint re-validation at request time remain mandatory before native network redemption is enabled.

### Implementation note — pending transaction binding (implemented baseline)

Rust now exposes an internal `find_site_integration_by_origin` lookup that normalizes an HTTPS origin and resolves it only from the Rust-owned registry. Pending OAuth transactions now capture the resolved integration ID/version, normalized Origin, exact exchange/bootstrap endpoint strings, and an origin-derived WebView profile key plus the originating WebView label. Callback observation and deep-link consumption re-resolve the current registry record and invalidate the transaction if the record was edited or deleted. The deep-link receiver still discards the opaque ticket; no native HTTP redemption or cookie installation is enabled.

The pending transaction remains process-memory-only. The label/profile-key binding is groundwork for pinning the actual native WebView handle and data store; it does not establish platform storage isolation by itself. The website-issued one-time handoff ticket remains authoritative when authorization completes in an external browser or genuine WeChat client, so local observation of the website callback is not required.


## Tauri 2.13 native cookie API assessment (2026-12-06)

The desktop branch pins Tauri 2.13.0. Its Rust `WebviewWindow` API exposes:

- `set_cookie(Cookie<'_>)` and `delete_cookie(Cookie<'_>)` for the window's WebView cookie store.
- `cookies_for_url(Url)` for inspecting cookies applicable to a URL, including HttpOnly and Secure cookies.
- The Cookie type is re-exported from Tauri's runtime and backed by the `cookie` crate.

This is a viable desktop adapter surface, but the existence of these methods is not proof that all Set-Cookie semantics survive conversion. The adapter must map only the validated fields and must be tested against actual WebView engines before being enabled.

Important platform constraints:

| Target | Tauri 2.13 profile isolation | Cookie API / implementation gate |
| --- | --- | --- |
| Windows / WebView2 | Supported with WebView2 Runtime 101+ | Use the originating WebviewWindow. Cookie inspection can deadlock when called synchronously; perform it only from an async command or a separate thread. Verify host-only semantics and all flags at runtime. |
| macOS / WKWebView | Supported on macOS 14+ | Use the originating WKWebsiteDataStore. Verify host-only semantics, persistence and flags at runtime. |
| iOS / WKWebView | Supported on iOS 17+ through the native profile identifier | Requires a separate mobile adapter and device tests; not implemented in this desktop branch. |
| Linux / WebKitGTK | Tauri profile_identifier unsupported | Do not claim per-site isolation. Cookie adapter remains gated on a proven isolation design. |
| Android / Android WebView | Tauri profile_identifier unsupported; generic Wry cookie inspection is documented as unsupported | Android CookieManager is process-wide. A dedicated isolated data-directory/process design and native adapter are required; not implemented here. |

For Windows, avoid calling `cookies()` or `cookies_for_url()` from a synchronous Tauri command or event handler. The WebView2 deadlock warning is documented by Tauri. The installation path must still use the original window's WebView and must not enumerate/export existing cookies.

The server's host-only requirement is especially important: the generic cookie representation and platform APIs must be verified to preserve the absence of a Domain attribute. If the target API can only create a domain-scoped cookie, that platform must reject the handoff rather than silently widening the cookie scope.

References:
- Tauri 2.13 WebviewWindow cookie APIs: https://docs.rs/tauri/2.13.0/tauri/webview/struct.WebviewWindow.html
- Tauri 2.13 profile identifier platform support: https://docs.rs/tauri/2.13.0/tauri/webview/struct.WebviewWindowBuilder.html
- Tauri Webview cookie API and Windows deadlock note: https://docs.rs/tauri/2.13.0/tauri/webview/struct.Webview.html

## Native HTTPS transport foundation (implemented, not yet wired to OAuth)

`desktop/src-tauri/src/native_transport.rs` now contains an isolated native POST transport:

- Uses Hickory's Tokio resolver initialized from the operating system DNS configuration (including VPN/split-DNS settings), with a hard three-second lookup deadline.
- Validates the complete A/AAAA answer set with the deny-by-default public-address validator; any private or special-use address rejects the whole set.
- Pins the validated socket addresses into the HTTP client's resolver override. The request URL retains the original DNS hostname, so TLS certificate validation and SNI remain tied to that hostname rather than the pinned IP.
- Uses a dedicated reqwest client with Rustls, `no_proxy()`, HTTPS-only mode, redirects disabled, connect/request timeouts, and no cookie store.
- Rejects non-2xx responses (including redirects) before reading their response bodies, and enforces request and streamed response body bounds; it does not trust Content-Length as the only size check. A stream-read failure clears the accumulated response buffer.
- Endpoint validation rejects non-HTTPS URLs, IP literals, URL credentials, query strings and fragments.

The transport is currently a native Rust helper only. It is not invoked by the OAuth/deep-link receiver, and no ticket or challenge is sent over the network. The header-preserving API `post_json_bounded_with_headers` returns each Set-Cookie field independently; it does not combine them with commas and does not automatically install cookies. The JSON-only compatibility API rejects unexpected Set-Cookie fields. A unit test verifies that two Set-Cookie fields remain separate. Its current unit tests cover endpoint policy, client construction, and header preservation; mock HTTPS integration tests for redirect responses, oversized streamed bodies, TLS hostname mismatch, DNS rebinding and timeout behavior are still required before enabling redemption. Do not treat the presence of this module as proof of production SSRF resistance or end-to-end authorization.


### Opaque handoff ticket input validation (2026-12-06)

- The desktop deep-link receiver now validates the ticket as a 32–2048 character base64url token (A-Z, a-z, 0-9, underscore, hyphen) before accepting the callback. Percent-decoded separators, padding, whitespace and other punctuation are rejected.
- This is input-shape validation only. The receiver still does not redeem, persist, emit or log the ticket; native ticket exchange remains disabled until a cooperating backend protocol and cookie-store adapter are implemented and tested.


### Versioned website handoff wire contract (2026-12-06)

The closed v1 request/response contract is documented in `docs/GAMEPILOT-WEBSITE-HANDOFF-PROTOCOL-V1.md`. It defines the ticket exchange JSON, the same-origin bootstrap JSON, response status/body rules, independent Set-Cookie headers, single-use/expiry requirements, and server-backed completion gate. This is a client/backend contract proposal, not evidence that a website backend implements it. Client redemption remains disabled pending native in-memory ticket handling, content-type/status enforcement, mock HTTPS integration tests, platform cookie adapters, and original-WebView verification.


### Native in-memory handoff transaction (2026-12-06)

- The deep-link receiver now transfers the validated opaque ticket into the existing Rust-owned pending OAuth transaction. The ticket is not included in the Tauri event payload and is not exposed to React/WebView JavaScript or persistent storage.
- A second handoff for the same transaction is rejected. A native-only take operation atomically removes the transaction and returns the ticket plus the pinned integration ID/version, origin, exchange/bootstrap endpoints, profile ID, and state for the future Exchange request.
- The take operation rejects transactions older than 10 minutes, handoffs older than 120 seconds, missing/changed integrations, and mismatched browser labels. Existing `clear_browser_oauth` paths drop an unredeemed ticket when the transaction is cancelled or its browser window is closed.
- A unit test exercises the handoff, private native retrieval, and one-shot consumption. This is still not an Exchange network call: the take operation has no production redemption consumer yet, and `handoff_received` remains distinct from `session_established`.


### Strict Ticket Exchange transport (2026-12-06)

- `native_transport::post_json_exchange` now enforces exactly HTTP 200, `Content-Type: application/json` with UTF-8 or no charset parameter, and zero `Set-Cookie` headers. It continues to use the existing DNS-pinned, HTTPS-only, redirect-free, bounded transport.
- `native_session::exchange_handoff_ticket` serializes the closed v1 request, invokes that strict transport, parses the closed `ExchangeResponse` schema (`deny_unknown_fields`), and validates protocol version, audience, exact origin, constant-time state match, challenge syntax, and the 120-second maximum expiry. It performs no retry and installs no cookies.
- Unit coverage was added for strict response metadata (wrong status, missing/wrong content type, unsupported charset, and unexpected cookies).
- Important boundary: this is a native callable Exchange implementation, not yet wired to a production handoff consumer. The native transaction still must be consumed by a coordinator that can continue through Bootstrap, platform cookie installation, and server-backed verification as one failure-cleaned flow. Do not emit `session_established` from the Exchange result.


### Strict Session Bootstrap adapter (2026-12-06)

- native_transport::post_json_bootstrap now accepts only HTTP 204, an empty response body, and 1–8 independent Set-Cookie fields. It uses the same DNS-pinned HTTPS-only transport with redirects and ambient proxy disabled; cookies remain separate header values and are never installed by the HTTP client.
- native_session::bootstrap_session serializes the closed v1 { protocol_version, challenge } request, checks the challenge token shape, then validates every returned cookie against the expected website host using the existing host-only, Secure, HttpOnly, explicit Path, bounded Max-Age and SameSite Lax/Strict rules.
- This helper returns validated cookie descriptions only. It does not mutate a WebView cookie store, does not retry the one-shot challenge, and is not connected to a production handoff coordinator. Platform cookie installation and clean same-origin server verification remain outstanding.
- Added unit coverage for exact 204, empty body, and 1–8 cookie-count bounds. Full mock HTTPS tests and platform CI must still validate the actual wire behavior.


### Platform cookie adapter investigation (2026-12-06)

- Tauri 2.13 exposes WebviewWindow set_cookie, delete_cookie, and cookies_for_url; its API delegates directly to the Wry runtime. This is an API surface, not proof that host-only semantics survive each backend.
- The locked Tauri dependency resolves Wry 0.58.2. In the Windows WebView2 backend, Wry maps cookie.domain() == None to an empty domain string and passes it to ICoreWebView2CookieManager::CreateCookie; it does not explicitly set or verify a host-only flag. The same backend reconstructs returned cookies by always assigning the WebView2 cookie Domain to the Rust cookie builder.
- In the WKWebView backend, Wry maps a missing Rust domain to an empty NSHTTPCookieDomain property. When reading cookies it always copies NSHTTPCookie.domain into the Rust cookie builder, so the public cookie::Cookie representation does not retain an explicit host-only flag. Its cookies_for_url implementation also compares cookie domain to URL domain by exact equality.
- Therefore, neither backend currently has sufficient demonstrated semantics to claim that a validated host-only cookie is installed and remains host-only. Do not work around this by setting .domain(expected_host): that would risk widening the cookie's scope. The v1 platform adapter remains blocked until backend behavior is proven by native integration tests or a lower-level platform API that explicitly preserves host-only scope.
- Current supported status: strict Exchange and Bootstrap produce validated cookie descriptions only. Cookie installation must fail closed; no session_established event may be emitted. Android remains unsupported by Tauri's cookie setter, and Linux is not in the current isolation support target.
- Required tests before enabling installation: install a host-only cookie on a test HTTPS origin; confirm it is sent to the exact host; confirm it is not sent to a sibling subdomain; read it back without losing scope metadata; confirm profile isolation between two origins; confirm deletion/rollback on partial installation failure.


#### Locked Wry source evidence

The Tauri 2.13.0 lockfile resolves Wry 0.58.2. The immutable Wry source revision is 77a538dbd176c31ea3f354ff0c80d1b698862106:

- Windows conversion source: https://github.com/tauri-apps/wry/blob/77a538dbd176c31ea3f354ff0c80d1b698862106/src/webview2/mod.rs
  - cookie_into_win32 maps a missing Rust domain to an empty HSTRING and passes it to WebView2 CreateCookie.
  - Wry does not call an IsHostOnly setter; this revision does not reference IsHostOnly at all.
  - cookie_from_win32 always reads Domain and assigns it to the Rust Cookie builder.
- macOS conversion source: https://github.com/tauri-apps/wry/blob/77a538dbd176c31ea3f354ff0c80d1b698862106/src/wkwebview/mod.rs
  - cookie_into_wkwebview maps a missing Rust domain to an empty NSString and inserts it as NSHTTPCookieDomain.
  - cookie_from_wkwebview always reads NSHTTPCookie.domain and assigns it to the Rust Cookie builder.

These source facts establish that Wry's abstraction does not preserve an explicit host-only bit in its round-trip model. They do not, by themselves, prove whether WebView2 or Foundation will store/send a cookie with host-only semantics when given an empty domain. That platform behavior remains unverified and must be tested on actual Windows and macOS runtimes before enabling installation.


### Platform semantics refinement — Apple exact-host domain mapping (2026-12-06)

A follow-up review of the current Apple API documentation clarifies an important distinction:

- Foundation documents that an HTTPCookie.domain value **without a leading dot** is sent only to the exact host; a value with a leading dot can be sent to other hosts in that domain: https://developer.apple.com/documentation/foundation/httpcookie/domain
- WKHTTPCookieStore is obtained from the WKWebsiteDataStore attached to the specific WKWebView, and its setCookie method adds the supplied cookie to that store: https://developer.apple.com/documentation/webkit/wkhttpcookiestore and https://developer.apple.com/documentation/webkit/wkhttpcookiestore/setcookie%28_%3Acompletionhandler%3A%29

This makes an Apple adapter using the exact host without a leading dot a **documented candidate**, rather than an unknown mapping. It still does not prove that Wry's empty-domain conversion is safe, nor that every required attribute and profile boundary survives the actual WKWebView runtime. The adapter must construct the cookie with the exact host (not an empty domain and not a leading-dot domain), install it only in the originating WKWebsiteDataStore, then verify actual HTTP requests to the exact host and a sibling host on supported macOS versions.

Windows remains unresolved: WebView2 exposes a Domain property and CreateCookie requires a domain value, but the documented API surface does not expose a separate host-only flag. Its documentation distinguishes values such as .bing.com, bing.com, and www.bing.com; this is not sufficient evidence that a cookie created for app.example.com cannot be sent to sub.app.example.com. Do not enable Windows installation until a real WebView2 runtime test proves exact-host-only transmission, or a lower-level supported API is identified.

**Updated decision:** macOS may proceed to a narrowly scoped native adapter prototype with runtime scope tests; Windows remains blocked pending proof. Neither platform is production-ready, and the production redemption coordinator remains disconnected. The prior blanket warning against setting domain(expected_host) applies to using the generic Wry path as an assumed cross-platform fix; it does not prohibit testing Apple's documented no-leading-dot exact-host mapping in a dedicated Apple adapter.


### macOS exact-host cookie adapter prototype (2026-12-06)

A platform-gated prototype now exists in `desktop/src-tauri/src/native_cookie_macos.rs` and is registered only for `target_os = "macos"`:

- It accepts only `ValidatedSessionCookie` records and a normalized HTTPS Origin.
- It rejects cookies whose `host_only` flag is false, whose host differs from the exact Origin host, or whose path/lifetime is invalid.
- It constructs the Tauri cookie with the exact host string and no leading dot, plus Secure, HttpOnly, SameSite, Path and Max-Age, then calls `set_cookie` on the exact `WebviewWindow` supplied by the caller.
- If an installation in the batch fails, it attempts to delete cookies installed earlier in that batch. It does not enumerate, export or clear unrelated cookies.
- Unit tests cover exact-host mapping, host mismatch, host-only flag and required cookie attributes.

This is an **unwired prototype**, not a production adapter: no production command or OAuth coordinator calls it; no `session_established` event can be emitted from it. The current tests validate Rust-side mapping only. Required macOS runtime tests remain outstanding: verify the actual WKHTTPCookieStore sends the cookie to the exact host but not sibling/parent hosts, confirm HttpOnly/Secure/SameSite/Path/Max-Age on real HTTP requests, verify separate `profile_identifier` stores remain isolated, and exercise rollback after a partial installation failure. Do not enable the production flow until those tests pass on supported macOS versions.


### Native-only popup and external-navigation URL handling (2026-12-06)

- Popup targets and external-scheme navigation targets are now retained in a bounded native-memory request map. The frontend receives only a redacted URL preview and a short-lived request handle.
- The handle is one-shot, expires after 60 seconds, is bound to the originating WebView label and registered origin, and the pending map is capped at 64 requests after expiry pruning.
- The native command consumes the handle before opening a popup in the source site's profile or handing an allowlisted external URL to the OS opener. The raw target URL is not passed through React or Tauri event payloads.
- Browser download event URLs are also passed through the credential-query redactor before being emitted to the frontend.
- Unit tests cover one-shot consumption, wrong-source rejection and expiry. These tests do not replace WebView runtime tests.
