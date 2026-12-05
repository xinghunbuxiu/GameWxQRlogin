import type { BrowserTabId, OAuthHandoff } from "./types";

export type OAuthCallbackValidation =
  | "valid"
  | "expired"
  | "redirect_mismatch"
  | "state_mismatch"
  | "provider_error"
  | "missing_code";

const MAX_HANDOFF_AGE_MS = 10 * 60 * 1000;
const MAX_STATE_LENGTH = 512;

function secureStringEqual(left: string, right: string): boolean {
  if (left.length !== right.length) return false;
  let difference = 0;
  for (let index = 0; index < left.length; index += 1) {
    difference |= left.charCodeAt(index) ^ right.charCodeAt(index);
  }
  return difference === 0;
}

function matchesRedirectTarget(expected: URL, actual: URL): boolean {
  if (
    expected.protocol !== "https:" ||
    actual.protocol !== expected.protocol ||
    actual.origin !== expected.origin ||
    actual.pathname !== expected.pathname ||
    actual.username ||
    actual.password ||
    actual.hash
  ) {
    return false;
  }

  for (const [key, value] of expected.searchParams) {
    if (actual.searchParams.getAll(key).length !== 1 || actual.searchParams.get(key) !== value) {
      return false;
    }
  }
  return true;
}

/**
 * Captures only the minimum in-memory metadata needed to validate a website-owned
 * OAuth authorization-code callback. It never persists or logs state or codes.
 *
 * This helper does not initiate authorization, intercept callbacks, or exchange
 * authorization codes. The website remains responsible for its own token exchange.
 */
export function createOAuthHandoff(
  tabId: BrowserTabId,
  authorizationUrl: string,
  now = Date.now(),
): OAuthHandoff | null {
  try {
    const authorization = new URL(authorizationUrl);
    if (authorization.protocol !== "https:" || authorization.username || authorization.password) return null;
    if (authorization.searchParams.get("response_type") !== "code") return null;

    const redirectValue = authorization.searchParams.get("redirect_uri");
    const state = authorization.searchParams.get("state");
    if (!redirectValue || !state || state.length > MAX_STATE_LENGTH) return null;

    const redirect = new URL(redirectValue);
    if (redirect.protocol !== "https:" || redirect.username || redirect.password || redirect.hash) return null;

    return {
      state,
      tabId,
      redirectUri: redirect.href,
      createdAt: now,
    };
  } catch {
    return null;
  }
}

/**
 * Validates a callback against one pending handoff. The callback URL and its
 * authorization code are deliberately not returned to callers.
 */
export function validateOAuthCallback(
  handoff: OAuthHandoff,
  callbackUrl: string,
  now = Date.now(),
): OAuthCallbackValidation {
  if (now < handoff.createdAt || now - handoff.createdAt > MAX_HANDOFF_AGE_MS) return "expired";

  let expected: URL;
  let actual: URL;
  try {
    expected = new URL(handoff.redirectUri);
    actual = new URL(callbackUrl);
  } catch {
    return "redirect_mismatch";
  }

  if (!matchesRedirectTarget(expected, actual)) return "redirect_mismatch";
  const callbackState = actual.searchParams.get("state");
  if (!callbackState || !secureStringEqual(handoff.state, callbackState)) return "state_mismatch";
  if (actual.searchParams.has("error")) return "provider_error";
  if (!actual.searchParams.get("code")) return "missing_code";

  return "valid";
}

/** In-memory, tab-bound, single-use handoff registry. Never write this to storage. */
export class OAuthHandoffRegistry {
  private readonly pendingByTab = new Map<BrowserTabId, OAuthHandoff>();

  begin(tabId: BrowserTabId, authorizationUrl: string, now = Date.now()): boolean {
    this.pendingByTab.delete(tabId);
    const handoff = createOAuthHandoff(tabId, authorizationUrl, now);
    if (!handoff) return false;
    this.pendingByTab.set(tabId, handoff);
    return true;
  }

  consume(tabId: BrowserTabId, callbackUrl: string, now = Date.now()): OAuthCallbackValidation {
    const handoff = this.pendingByTab.get(tabId);
    if (!handoff) return "state_mismatch";

    // Delete before validation so even invalid callbacks cannot replay this attempt.
    this.pendingByTab.delete(tabId);
    return validateOAuthCallback(handoff, callbackUrl, now);
  }

  clearTab(tabId: BrowserTabId): void {
    this.pendingByTab.delete(tabId);
  }

  clearAll(): void {
    this.pendingByTab.clear();
  }
}
