# Lixh Browser Cloud Architecture (Decision Record)

Date: 2026-12-06  
Status: Accepted for prototype; production rollout is gated by runtime tests.

## 1. Product direction

Lixh Browser is no longer being developed as a locally embedded desktop browser. The target product is a **cloud browser automation and session workspace**:

- A React web console runs in an ordinary desktop browser (Windows 7/10/11 compatibility is therefore a console/browser concern, not a local Chromium embedding requirement).
- Playwright workers run isolated browser sessions on the server.
- Users can select Android-like or iPhone-like browser profiles, execute authorized workflows, and inspect the live session and its evidence.
- Each task produces a timeline, screenshots, trace, optional video, console/page errors, and a redacted network summary.
- Notifications (including future WeChat delivery) are emitted from a server-side event system, not by automating the WeChat client.

The existing Tauri project and PR #2 remain preserved as historical implementation work. Do not merge PR #2 or delete its code as part of this pivot. Reuse React components and validated OAuth/session protocol concepts selectively; remove Tauri-specific calls only from the new cloud-console path.

## 2. Architecture

1. **React console**: task creation, device profile selection, session view, event timeline, artifacts, session controls, and notification settings.
2. **API/control plane**: authentication, authorization, task lifecycle, worker assignment, session ownership, event delivery, artifact metadata, retention and audit.
3. **Playwright worker (Node.js + TypeScript)**: owns browser processes and contexts. Workers do not accept arbitrary shell commands or arbitrary Playwright source from clients.
4. **Browser engines**:
   - Android-like profile: Playwright Chromium device emulation (viewport, DPR, touch, mobile UA and browser context settings).
   - iPhone-like profile: Playwright WebKit device emulation using an iPhone descriptor.
   - These are browser/device emulations, not real Android or iOS operating systems.
5. **Evidence storage**: screenshots, Playwright Trace, optional video, timeline events and redacted network metadata. Artifacts are private and scoped to the owning user/task.
6. **Realtime channel**: authenticated WebSocket for task events and control messages. Live image delivery is a separate capability (initial prototype may use bounded screenshot streaming; production may use a dedicated WebRTC/VNC-style display service).
7. **Notification adapters**: internal event bus first; WeChat/WeCom/public-account adapters later, subject to the account's official API and message-template permissions.

## 3. Emulation truth table

| Target | Playwright mode | What it proves | What it does not prove |
|---|---|---|---|
| Android-like web | Chromium + Android device descriptor | Responsive layout, touch emulation, mobile viewport and Chromium behavior | Android OS, installed Chrome build, native app or WebView behavior |
| iPhone-like web | WebKit + iPhone device descriptor | WebKit-based mobile layout and browser behavior | Exact iOS Safari build, iOS OS behavior, native app or WeChat JS bridge |
| Real Android | Physical device/device farm adapter (later) | Actual Android browser/device behavior | iOS behavior |
| Real iPhone | Physical iOS device/device farm adapter (later) | Actual iOS Safari behavior | WeChat JS bridge unless tested in actual WeChat |

A spoofed MicroMessenger User-Agent is not a WeChat runtime. WeixinJSBridge, WeChat OAuth, share/payment SDK behavior and in-app browser restrictions must be tested in a real supported WeChat client. Lixh Browser must not fabricate these APIs.

## 4. Session and security invariants

- One task/session receives a dedicated Playwright BrowserContext; no context sharing between users or tasks by default.
- A session supports up to five pages/tabs inside that same context. Website-created popups are registered automatically; tab switching changes the active page used by navigation, actions and screenshots. All tabs inherit the same session cookies/storage and network request guard.
- Browser process isolation may be strengthened by one worker process/container per trust boundary. Do not treat BrowserContext alone as a hostile-code sandbox.
- Context storage state, cookies, OAuth tickets and credentials are secrets: encrypt at rest, never expose in ordinary API responses, logs, screenshots, traces or timeline payloads.
- Trace/video capture must be configured and reviewed for sensitive form values, authorization headers, query strings and page content. Redaction is required before artifacts become user-visible.
- Worker navigation must defend against SSRF: resolve and validate all A/AAAA records, reject loopback/private/link-local/multicast/reserved destinations, revalidate redirects and subresources where enforceable, and apply network egress policy. URL syntax validation alone is insufficient.
- Restrict browser downloads/uploads, filesystem access, clipboard, permissions, geolocation and popups through explicit policy.
- Use short-lived, single-use control-plane grants to attach a console to a session. Authenticate WebSocket upgrades and authorize every message against the session owner.
- Stop and destroy contexts on task termination/lease expiry; apply bounded CPU, memory, wall-clock, page count, download size and artifact retention.
- Never accept arbitrary client-supplied JavaScript, Node code, shell commands or Playwright scripts in the first release. Use a versioned allow-listed action schema.

## 5. Live view and evidence model

A session has two distinct output paths:

- **Evidence path**: action timeline, screenshots, Trace ZIP, optional completed video, console/page errors and redacted request/response metadata.
- **Live path**: authenticated low-latency frames and user input forwarding. Playwright Trace is not a live desktop stream. The first spike should prove a bounded screenshot stream and remote input; only then select WebRTC or a dedicated browser-display service.

Timeline event schema should be versioned and contain: event id, task id, monotonic sequence, timestamp, action type, sanitized target/URL, outcome, duration, screenshot/artifact references and safe error summary. Do not store raw secrets or full request bodies.

## 6. Migration boundary

- Preserve desktop/src/browser as a reference for address/navigation, bookmarks/history, profile management and sharing UX.
- The new console must use an API client interface, not Tauri invoke, native window labels or local filesystem paths.
- Existing Rust OAuth handoff validation and website-owned session protocol are reference material only. Cloud browser authentication must be redesigned around server-owned identity and per-session context; do not forward the old local deep-link ticket flow into workers without a threat review.
- Keep the existing PR #2 Draft and unmerged. This new work proceeds on feature/gamepilot-playwright-cloud-v1.

## 7. Prototype acceptance gates

1. Node.js worker starts pinned Playwright browsers and reports exact engine/browser versions.
2. Create Android-like Chromium and iPhone-like WebKit contexts from named, versioned device descriptors.
3. Two simultaneous sessions cannot observe each other's cookies, localStorage, IndexedDB or cache.
4. Session lifecycle (create, attach, navigate, stop, expiry and cleanup) is authenticated and owner-scoped.
5. Timeline records actions and screenshots; Trace and optional video are saved to private artifact storage.
6. Live-view spike streams frames and accepts bounded pointer/touch/keyboard input without exposing worker ports.
7. SSRF and artifact-redaction tests pass before allowing arbitrary external destinations.
8. A real Android device and a real iPhone/WeChat client remain separate future acceptance targets; emulation must not be reported as real-device certification.

## 8. Initial implementation sequence

- Phase A: worker package, pinned dependencies, health/version endpoint, typed task/action schema.
- Phase B: isolated context lifecycle and Android/iPhone emulation presets.
- Phase C: controlled navigation and action timeline with screenshots.
- Phase D: Trace/video artifact pipeline with private access and redaction.
- Phase E: authenticated console API adapter and session history UI.
- Phase F: live view spike, then choose production streaming transport.
- Phase G: notification event bus; add official WeChat/WeCom adapter only after account capability review.
