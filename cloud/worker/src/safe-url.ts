import { lookup } from "node:dns/promises";
import { isIP } from "node:net";
import ipaddr from "ipaddr.js";

export type SafeUrlResult = { ok: true; url: URL } | { ok: false; reason: string };

const blockedHostSuffixes = [".localhost", ".local", ".internal", ".test", ".invalid"];
const blockedHostnames = new Set(["localhost", "metadata.google.internal", "metadata"]);

function isPublicAddress(address: string): boolean {
  try {
    const parsed = ipaddr.process(address);
    return parsed.range() === "unicast";
  } catch {
    return false;
  }
}

/**
 * Application-layer SSRF screening. Production workers MUST additionally run
 * behind an egress firewall/proxy that blocks private, link-local and metadata
 * networks; DNS validation alone cannot eliminate rebinding/TOCTOU races.
 */
export async function validateExternalUrl(input: string): Promise<SafeUrlResult> {
  if (typeof input !== "string" || input.length < 8 || input.length > 2048) {
    return { ok: false, reason: "URL length is invalid" };
  }

  let url: URL;
  try {
    url = new URL(input);
  } catch {
    return { ok: false, reason: "URL is invalid" };
  }

  if (url.protocol !== "https:") return { ok: false, reason: "only HTTPS destinations are allowed" };
  if (url.username || url.password) return { ok: false, reason: "URL credentials are not allowed" };
  if (url.port && url.port !== "443") return { ok: false, reason: "non-standard ports are not allowed" };

  const hostname = url.hostname.toLowerCase().replace(/\.$/, "");
  if (!hostname || blockedHostnames.has(hostname) ||
      blockedHostSuffixes.some(suffix => hostname.endsWith(suffix))) {
    return { ok: false, reason: "local or reserved hostnames are not allowed" };
  }

  if (isIP(hostname)) {
    if (!isPublicAddress(hostname)) return { ok: false, reason: "non-public IP destinations are not allowed" };
    return { ok: true, url };
  }

  let records: Array<{ address: string; family: number }>;
  try {
    records = await lookup(hostname, { all: true, verbatim: true });
  } catch {
    return { ok: false, reason: "destination DNS resolution failed" };
  }
  if (records.length === 0 || records.some(record => !isPublicAddress(record.address))) {
    return { ok: false, reason: "destination resolves to a non-public address" };
  }

  return { ok: true, url };
}
