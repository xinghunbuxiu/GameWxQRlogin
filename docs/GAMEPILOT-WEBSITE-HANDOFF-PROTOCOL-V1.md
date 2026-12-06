# GamePilot Website Handoff Protocol v1

Status: **client contract proposal; backend implementation and end-to-end use are not enabled**.

This document defines the wire contract required before the desktop client may redeem a website-issued handoff ticket. It is intentionally versioned and closed. The client must not infer alternate field names, accept undocumented fields, or fall back to OAuth authorization codes or provider access tokens.

## Trust model

- The registered integration is Rust-owned. The client resolves `integration_id`, normalized `origin`, exact `exchange_endpoint`, and exact `session_bootstrap_endpoint` from that record; the deep link supplies none of them.
- The website backend is responsible for completing the real provider OAuth flow, validating the provider callback, binding the handoff ticket to the initiating website session and OAuth state, and enforcing single-use redemption.
- The opaque ticket is a short-lived bearer credential. It may enter native process memory only after the deep-link transaction has been matched. It must never enter React, WebView JavaScript, URLs other than the registered app deep link, browser history, logs, telemetry, crash reports, or persistent storage.
- Every request is sent by the native HTTPS transport with redirects disabled, no proxy, no ambient cookie jar, strict DNS/IP validation, TLS hostname verification, timeouts, and bounded bodies.

## 1. Ticket exchange

**Request**

- Method: `POST`
- URL: exact Rust-owned `exchange_endpoint`
- Content-Type: `application/json`
- Accept: `application/json`
- Success status: `200 OK`
- Maximum request body: 16 KiB
- Maximum response body: 16 KiB
- Response must not contain any `Set-Cookie` header.

JSON request (closed schema):

```json
{
  "protocol_version": 1,
  "integration_id": "opaque-rust-owned-integration-id",
  "origin": "https://app.example.com",
  "state": "oauth-state-from-native-pending-transaction",
  "ticket": "base64url-one-time-website-ticket"
}
```

Field constraints:
- `protocol_version` is integer `1`.
- `integration_id` must exactly match the Rust-owned integration record ID.
- `origin` must exactly match the normalized registered HTTPS origin.
- `state` must exactly match the pending native transaction state.
- `ticket` is 32–2048 characters using only Base64URL characters `A-Z a-z 0-9 _ -`.

**Success response**

```json
{
  "protocol_version": 1,
  "audience": "opaque-rust-owned-integration-id",
  "origin": "https://app.example.com",
  "state": "oauth-state-from-native-pending-transaction",
  "expires_at": 1790000000,
  "challenge": "base64url-one-time-bootstrap-challenge"
}
```

The response schema is closed; unknown fields are rejected. The existing Rust validator additionally requires:
- `protocol_version == 1`;
- exact `audience`, `origin`, and constant-time state match;
- `expires_at` is a Unix timestamp strictly in the future and no more than 120 seconds ahead;
- `challenge` is 32–512 Base64URL characters.

The backend must atomically consume the ticket at most once. A duplicate, expired, wrong-audience, wrong-origin, wrong-state, revoked, or already-used ticket must fail. A successful exchange returns only the short-lived challenge; it must not return provider tokens, session cookies, refresh tokens, or a general-purpose API token.

Recommended error statuses: `400` malformed request, `401` invalid/expired/replayed ticket, `409` already consumed, `410` expired, `429` rate limited. Error bodies must be generic and contain no credential values. The client treats every non-200 response as terminal failure and does not retry automatically.

## 2. Same-origin session bootstrap

**Request**

- Method: `POST`
- URL: exact Rust-owned `session_bootstrap_endpoint`
- Its origin must equal the registered website origin.
- Content-Type: `application/json`
- Accept: `application/json`
- Success status: `204 No Content`
- Maximum request body: 8 KiB
- Response body must be empty.
- Response may contain 1–8 independent `Set-Cookie` headers and no other credential transport.
- Redirects are forbidden.

JSON request (closed schema):

```json
{
  "protocol_version": 1,
  "challenge": "base64url-one-time-bootstrap-challenge"
}
```

The challenge is valid only until `expires_at` from the exchange response and is consumed atomically once. The backend must verify its audience, origin, expiry, and replay status before issuing the website session.

Every session cookie must be issued as a separate `Set-Cookie` header. The current native validator requires:
- no `Domain` attribute (host-only cookie);
- `Secure` and `HttpOnly`;
- explicit `Path`;
- positive `Max-Age` no greater than 30 days;
- `SameSite=Lax` or `SameSite=Strict`;
- no `Expires`, `Partitioned`, unknown extensions, duplicate attributes, or duplicate cookie names.

Example response headers:

```http
HTTP/1.1 204 No Content
Set-Cookie: GPSESSION=opaque-value; Path=/; Max-Age=3600; Secure; HttpOnly; SameSite=Lax
Set-Cookie: GPDEVICE=opaque-device-value; Path=/; Max-Age=3600; Secure; HttpOnly; SameSite=Strict
```

The values above are illustrative only. The website must use its actual session cookie policy. The current macOS adapter prototype maps a host-only cookie to an explicit exact-host Domain value because of the available Tauri API; it therefore rejects the `__Host-` cookie-name prefix, whose browser invariant requires the Domain attribute to be absent. Do not issue a `__Host-` session cookie to this prototype. This limitation must be revisited if a lower-level WKHTTPCookieStore mapping becomes available. If the site's session requires a Domain cookie, SameSite=None, partitioning, or another unsupported attribute, this v1 contract is incompatible; do not weaken native validation to make it work.

## 3. Completion verification

After native cookie installation into the exact originating WebView profile, the client navigates that same WebView to a clean same-origin URL without ticket, challenge, state, or OAuth code.

The website must expose a server-backed authenticated result through its normal application flow. The client may emit `session_established` only after that result is observed and bound to the originating WebView and expected origin. Cookie API success alone is not success.

## 4. Failure and cleanup

- Ticket exchange failure: discard the ticket and invalidate the pending transaction.
- Bootstrap failure: discard challenge and all returned cookie values; do not install any cookie.
- Cookie validation or installation failure: fail closed and require a fresh user-authorized OAuth flow.
- Timeout, app shutdown, originating WebView close, integration edit/delete, profile mismatch, or transaction expiry: invalidate the transaction and clear transient secrets.
- No automatic retry with a consumed ticket or challenge.
- UI/events expose only coarse status codes; never include ticket, challenge, cookie value, provider code, or raw response body.

## 5. Client implementation gates

This contract does not mean the client flow is implemented. Before enabling it, the client still needs:
1. a native-only one-shot handoff transaction that retains the ticket only in process memory and consumes it atomically;
2. strict request/response Content-Type and status validation, including rejection of unexpected exchange `Set-Cookie` headers;
3. the two HTTPS calls wired to the pinned native transport;
4. a mock HTTPS integration test server covering replay, expiry, wrong origin/audience/state, redirects, oversized bodies, multiple Set-Cookie headers, and TLS/DNS failures;
5. platform cookie adapters that prove host-only semantics and preserve every required cookie attribute;
6. server-backed completion verification in the original WebView.

Until all gates pass, the app must continue to report only `handoff_received`, never `session_established`.
