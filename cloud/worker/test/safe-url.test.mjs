import assert from "node:assert/strict";
import { test } from "node:test";
import { validateExternalUrl } from "../dist/safe-url.js";

test("rejects non-HTTPS and credential-bearing URLs", async () => {
  assert.equal((await validateExternalUrl("http://example.com")).ok, false);
  assert.equal((await validateExternalUrl("https://user:pass@example.com")).ok, false);
});

test("rejects loopback, private, link-local and metadata destinations", async () => {
  for (const address of [
    "https://127.0.0.1/",
    "https://10.0.0.1/",
    "https://172.16.0.1/",
    "https://192.168.1.1/",
    "https://169.254.169.254/",
    "https://[::1]/",
    "https://[fc00::1]/",
    "https://[fe80::1]/",
    "https://localhost/",
    "https://metadata.google.internal/"
  ]) {
    assert.equal((await validateExternalUrl(address)).ok, false, address);
  }
});

test("rejects non-standard ports and reserved suffixes", async () => {
  assert.equal((await validateExternalUrl("https://example.com:8443/")).ok, false);
  assert.equal((await validateExternalUrl("https://service.internal/")).ok, false);
  assert.equal((await validateExternalUrl("https://site.test/")).ok, false);
});

test("accepts a public HTTPS hostname when DNS resolves publicly", async () => {
  const result = await validateExternalUrl("https://example.com/");
  assert.equal(result.ok, true, result.ok ? "" : result.reason);
});
