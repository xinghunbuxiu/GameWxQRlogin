import test from "node:test";
import assert from "node:assert/strict";
import {
  createOAuthHandoff,
  OAuthHandoffRegistry,
  validateOAuthCallback,
} from "./oauth.ts";

const AUTH_URL = "https://identity.example.test/authorize?client_id=client-a&response_type=code&redirect_uri=https%3A%2F%2Fapp.example.test%2Fcallback%3Ftenant%3D1&state=state-123";
const CALLBACK = "https://app.example.test/callback?tenant=1&state=state-123&code=one-time-code";

test("captures only HTTPS authorization-code handoffs", () => {
  const handoff = createOAuthHandoff("tab-a", AUTH_URL, 1_000);
  assert.deepEqual(handoff, {
    tabId: "tab-a",
    state: "state-123",
    redirectUri: "https://app.example.test/callback?tenant=1",
    createdAt: 1_000,
  });
  assert.equal(createOAuthHandoff("tab-a", AUTH_URL.replace("response_type=code", "response_type=token"), 1_000), null);
  assert.equal(createOAuthHandoff("tab-a", AUTH_URL.replace("https://identity", "http://identity"), 1_000), null);
});

test("accepts a matching, unexpired callback", () => {
  const handoff = createOAuthHandoff("tab-a", AUTH_URL, 1_000);
  assert.ok(handoff);
  assert.equal(validateOAuthCallback(handoff, CALLBACK, 2_000), "valid");
});

test("rejects callback state mismatch and missing state", () => {
  const handoff = createOAuthHandoff("tab-a", AUTH_URL, 1_000);
  assert.ok(handoff);
  assert.equal(validateOAuthCallback(handoff, CALLBACK.replace("state-123", "attacker-state"), 2_000), "state_mismatch");
  assert.equal(validateOAuthCallback(handoff, "https://app.example.test/callback?tenant=1&code=abc", 2_000), "state_mismatch");
});

test("rejects callback origin, path, and required query mismatch", () => {
  const handoff = createOAuthHandoff("tab-a", AUTH_URL, 1_000);
  assert.ok(handoff);
  assert.equal(validateOAuthCallback(handoff, CALLBACK.replace("app.example.test", "evil.example.test"), 2_000), "redirect_mismatch");
  assert.equal(validateOAuthCallback(handoff, CALLBACK.replace("/callback", "/other"), 2_000), "redirect_mismatch");
  assert.equal(validateOAuthCallback(handoff, CALLBACK.replace("tenant=1", "tenant=2"), 2_000), "redirect_mismatch");
});

test("rejects expired attempts, provider errors, and callbacks without a code", () => {
  const handoff = createOAuthHandoff("tab-a", AUTH_URL, 1_000);
  assert.ok(handoff);
  assert.equal(validateOAuthCallback(handoff, CALLBACK, 601_001), "expired");
  assert.equal(validateOAuthCallback(handoff, "https://app.example.test/callback?tenant=1&state=state-123&error=access_denied", 2_000), "provider_error");
  assert.equal(validateOAuthCallback(handoff, "https://app.example.test/callback?tenant=1&state=state-123", 2_000), "missing_code");
});

test("registry is tab-bound and consumes an attempt exactly once", () => {
  const registry = new OAuthHandoffRegistry();
  assert.equal(registry.begin("tab-a", AUTH_URL, 1_000), true);
  assert.equal(registry.consume("tab-b", CALLBACK, 2_000), "state_mismatch");
  assert.equal(registry.consume("tab-a", CALLBACK, 2_000), "valid");
  assert.equal(registry.consume("tab-a", CALLBACK, 2_000), "state_mismatch");
});

test("a failed replacement cannot leave an older attempt active", () => {
  const registry = new OAuthHandoffRegistry();
  assert.equal(registry.begin("tab-a", AUTH_URL, 1_000), true);
  assert.equal(registry.begin("tab-a", "https://identity.example.test/authorize?response_type=token", 2_000), false);
  assert.equal(registry.consume("tab-a", CALLBACK, 3_000), "state_mismatch");
});
