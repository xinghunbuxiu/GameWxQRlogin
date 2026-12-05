# GamePilot native session-bootstrap POST adapters

Status: implementation design gate; no adapter is claimed implemented by this document.

## Decision

A session bootstrap challenge must be submitted as a top-level HTTPS POST by the **original native WebView**. The challenge must not enter page JavaScript, React state, Tauri events, logs, URL/query/fragment, browser history, analytics, or a copied cookie jar.

Tauri 2's portable WebView API exposes URL navigation, but does not expose a portable top-level navigation API accepting an HTTP method and request body. The current GamePilot code therefore must not use `Webview::navigate` as if it could submit a POST body.

The native adapter boundary is:

```text
submit_session_bootstrap(
  originating_webview_handle,
  exact_https_origin,
  exact_bootstrap_url,
  one_time_challenge_bytes
) -> navigation_handle/result
```

The adapter accepts no caller-supplied WebView label or destination URL from the deep-link callback. The native pending transaction owns the WebView handle, integration ID, normalized origin, exact endpoint and challenge lifecycle.

## Platform capability assessment

| Platform | Native API candidate | Assessment |
| --- | --- | --- |
| Windows / WebView2 | `ICoreWebView2.NavigateWithWebResourceRequest` with an `ICoreWebView2WebResourceRequest` created from the same WebView2 environment | Supports GET/POST with body, but Microsoft explicitly documents that request data is stored with the navigation history entry and may be sent again on back/forward. This conflicts with the current strict requirement that the challenge never enter browser history. **Do not enable this adapter yet.** It remains unsupported unless an implementation proves that the challenge body cannot be replayed or recovered from history without weakening the requirement. A one-time server challenge alone prevents successful replay but does not satisfy the no-secret-in-history requirement. |
| macOS / WKWebView | `WKWebView.load(URLRequest)` with method POST and `httpBody` | API supports loading a URLRequest. Must verify the exact WKWebView instance and website data store are reused. Must test redirect behavior and confirm request body does not become available to page script or persisted in history. |
| iOS / WKWebView | Same `WKWebView.load(URLRequest)` API | Native API candidate exists, but GamePilot iOS Helper is not implemented by this desktop branch. Needs its own native adapter and device tests. |
| Android / Android WebView | `WebView.postUrl(url, postData)` | API supports POST into the WebView. Android Helper implementation and same-WebView/session tests remain separate work. |
| Linux / WebKitGTK | `webkit_web_view_load_request(WebKitWebView*, WebKitURIRequest*)` | The documented request object exposes a URI request, but the reviewed API surface does not establish a supported way to attach POST body/method. Treat as unsupported until a native implementation and tests prove otherwise. Do not emulate it with page JavaScript or a second HTTP client. |

References:
- Tauri WebView navigation API: https://docs.rs/tauri/latest/tauri/webview/struct.Webview.html
- Tauri/Wry native runtime handles: https://v3.tauri.app/develop/webview-runtime/
- WebView2 POST navigation and redirect/history caveats: https://learn.microsoft.com/en-us/dotnet/api/microsoft.web.webview2.core.corewebview2.navigatewithwebresourcerequest
- WKWebView request loading: https://developer.apple.com/documentation/webkit/wkwebview
- Android WebView.postUrl: https://developer.android.com/reference/android/webkit/WebView#postUrl(java.lang.String,byte[] )
- WebKitGTK load_request: https://webkitgtk.org/reference/webkit2gtk/stable/class.WebView.html

## Required native flow

1. The user starts authorization from a known GamePilot site workspace.
2. Native code creates a random transaction/state and pins the actual originating WebView handle, integration ID, normalized origin, exact exchange endpoint and exact same-origin bootstrap endpoint.
3. The system browser / genuine WeChat client performs the provider flow. The cooperating website backend completes provider validation and website-side identity establishment.
4. The app receives only the opaque website handoff ticket and state. It validates and atomically consumes the local pending transaction.
5. Native code redeems the ticket over HTTPS against the previously configured exact exchange endpoint. It validates TLS, response size/content type/schema, integration audience, origin, transaction, expiry and one-time semantics. Redirects are disabled for the exchange request. DNS resolution and every redirect/connection target must be checked against loopback, private, link-local, reserved and otherwise non-public address ranges to prevent SSRF/DNS rebinding.
6. The exchange returns only a narrowly scoped, short-lived, one-time bootstrap challenge. No provider token, website cookie, or general-purpose session credential is returned.
7. Native code invokes the platform adapter against the pinned originating WebView and exact same-origin bootstrap endpoint. The request must be POST; challenge bytes are passed only to the native request API.
8. The server atomically consumes the challenge, sets its own HttpOnly + Secure + appropriate SameSite cookie, and redirects to a clean same-origin URL. No cross-origin redirect is permitted while a challenge is in flight.
9. Native code verifies the final clean URL is HTTPS and same-origin, and receives an explicit completion result from the website's server contract. Only then may the app emit `session_established`.
10. Every failure consumes/invalidates the local transaction, clears in-memory challenge bytes, emits a coarse failure status, and requires a new user-initiated authorization.

## Additional WebView2-specific guardrails

WebView2 documents that request headers are sent with the initial request and every redirect and that the request is stored with the navigation history entry. This is a direct conflict with the current requirement that the challenge never enter browser history. Therefore:
- The current WebView2 API candidate is **not approved for production use** under this contract.
- Do not claim that a one-time challenge solves history exposure: it only makes replay fail at the server; the request body may still remain in the native history entry.
- Do not put the challenge in an Authorization header.
- Do not accept redirects to another origin; enforce same-origin at the navigation/resource layer and fail closed.
- A proposed history-clearing or alternate-WebView strategy must be experimentally shown to remove the request body while preserving the original site's session/profile semantics. If it cannot, Windows handoff must report unsupported.
- Do not use this route for arbitrary website form submissions. It is a narrowly scoped internal protocol.

## Acceptance tests before enabling a platform

- POST is issued by the original WebView and uses its existing website data store.
- Challenge never appears in JS-visible globals, DOM, React events, logs, telemetry, URL, history entries, or app storage.
- No challenge is sent to a cross-origin redirect target.
- The server rejects expired, replayed, wrong-origin, wrong-audience and wrong-transaction challenges, including concurrent redemption.
- Cookie flags and scope are asserted by a cooperating test server.
- The clean final URL is same-origin and contains no ticket/challenge/state/code.
- Back, forward, reload, duplicate deep link, app restart and WebView close during the flow fail closed.
- A platform with no proven native POST adapter reports `unsupported`; it never falls back to JS fetch, hidden forms, cookie copying or localStorage token injection.

## Current implementation status

The current GamePilot desktop integration registry only stores local endpoint configuration. The deep-link receiver validates and discards the opaque ticket. Native HTTPS redemption, the platform POST adapter, challenge completion verification and actual website session establishment are not implemented. This document is a design/verification gate, not a feature-completion claim.
