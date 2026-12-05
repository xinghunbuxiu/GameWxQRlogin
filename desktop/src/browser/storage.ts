import type {
  BrowserBookmark,
  BrowserHistoryEntry,
  BrowserSharePayload,
  BrowserSiteProfile,
} from "./types";

const BOOKMARKS_KEY = "gamepilot.web.bookmarks.v1";
const HISTORY_KEY = "gamepilot.web.history.v1";
const PROFILES_KEY = "gamepilot.web.profiles.v1";
const MAX_HISTORY = 500;
const CREDENTIAL_QUERY_KEYS = new Set([
  "code", "state", "token", "access_token", "refresh_token",
  "id_token", "auth", "authorization", "ticket", "signature",
]);

function readArray<T>(key: string): T[] {
  try {
    const value: unknown = JSON.parse(window.localStorage.getItem(key) ?? "[]");
    return Array.isArray(value) ? value as T[] : [];
  } catch {
    return [];
  }
}

function writeArray<T>(key: string, value: T[]): void {
  window.localStorage.setItem(key, JSON.stringify(value));
}

export function normalizeWebUrl(input: string): URL {
  const value = input.trim();
  if (!value) throw new Error("请输入网址。");
  const candidate = /^[a-z][a-z\d+.-]*:\/\//i.test(value)
    ? value
    : `https://${value}`;
  let parsed: URL;
  try {
    parsed = new URL(candidate);
  } catch {
    throw new Error("网址格式无效。");
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new Error("浏览器仅允许打开 HTTP 或 HTTPS 网页。");
  }
  if (!parsed.hostname) throw new Error("网址缺少主机名。");
  return parsed;
}

export function classifyNavigation(input: string): { kind: "web" | "external" | "blocked"; url: string; reason?: string } {
  const value = input.trim();
  const schemeMatch = value.match(/^([a-z][a-z\\d+.-]*):/i);
  const isHostPort = /^(?:localhost|(?:[a-z0-9-]+\\.)+[a-z0-9-]+|\\d{1,3}(?:\\.\\d{1,3}){3}):\\d+(?:\\/|$)/i.test(value);
  if (schemeMatch && !isHostPort) {
    const scheme = schemeMatch[1].toLowerCase();
    if (["mailto", "tel", "weixin"].includes(scheme)) return { kind: "external", url: value };
    if (scheme !== "http" && scheme !== "https") {
      return { kind: "blocked", url: value, reason: `出于安全原因，禁止打开 ${scheme}: 协议。` };
    }
  }
  try {
    const url = normalizeWebUrl(value);
    return { kind: "web", url: url.toString() };
  } catch (error) {
    return { kind: "blocked", url: value, reason: error instanceof Error ? error.message : "网址无效。" };
  }
}

/** Origin-scoped by design: subdomains and ports do not silently share a profile. */
export function siteProfileId(input: string): string {
  const url = normalizeWebUrl(input);
  return `origin:${url.origin.toLowerCase()}`;
}

export function sanitizeHistoryUrl(input: string): string {
  const url = normalizeWebUrl(input);
  url.username = "";
  url.password = "";
  for (const key of [...url.searchParams.keys()]) {
    if (CREDENTIAL_QUERY_KEYS.has(key.toLowerCase())) url.searchParams.delete(key);
  }
  url.hash = "";
  return url.toString();
}

export function createSharePayload(title: string, input: string): BrowserSharePayload {
  const url = normalizeWebUrl(input);
  url.username = "";
  url.password = "";
  for (const key of [...url.searchParams.keys()]) {
    if (CREDENTIAL_QUERY_KEYS.has(key.toLowerCase())) url.searchParams.delete(key);
  }
  url.hash = "";
  return { title: title.trim() || url.hostname, url: url.toString() };
}

export function listBookmarks(): BrowserBookmark[] {
  return readArray<BrowserBookmark>(BOOKMARKS_KEY).sort((a, b) => b.createdAt - a.createdAt);
}

export function addBookmark(title: string, input: string): BrowserBookmark {
  const url = normalizeWebUrl(input);
  const safeUrl = sanitizeHistoryUrl(url.toString());
  const bookmarks = readArray<BrowserBookmark>(BOOKMARKS_KEY);
  const existing = bookmarks.find(item => item.url === safeUrl);
  if (existing) return existing;
  const bookmark: BrowserBookmark = {
    id: crypto.randomUUID(),
    title: title.trim() || url.hostname,
    url: safeUrl,
    createdAt: Date.now(),
  };
  writeArray(BOOKMARKS_KEY, [bookmark, ...bookmarks]);
  return bookmark;
}

export function removeBookmark(id: string): void {
  writeArray(BOOKMARKS_KEY, readArray<BrowserBookmark>(BOOKMARKS_KEY).filter(item => item.id !== id));
}

export function recordVisit(input: {
  title: string;
  url: string;
  profileId: string;
  privateSession?: boolean;
}): void {
  if (input.privateSession) return;
  const url = sanitizeHistoryUrl(input.url);
  const entry: BrowserHistoryEntry = {
    id: crypto.randomUUID(),
    title: input.title.trim() || new URL(url).hostname,
    url,
    visitedAt: Date.now(),
    profileId: input.profileId,
  };
  const history = readArray<BrowserHistoryEntry>(HISTORY_KEY)
    .filter(item => item.url !== url);
  writeArray(HISTORY_KEY, [entry, ...history].slice(0, MAX_HISTORY));
}

export function listHistory(): BrowserHistoryEntry[] {
  return readArray<BrowserHistoryEntry>(HISTORY_KEY).sort((a, b) => b.visitedAt - a.visitedAt);
}

export function clearHistory(): void {
  window.localStorage.removeItem(HISTORY_KEY);
}

export function clearSiteProfiles(): void {
  window.localStorage.removeItem(PROFILES_KEY);
}

export function clearHistoryForProfile(profileId: string): void {
  writeArray(HISTORY_KEY, readArray<BrowserHistoryEntry>(HISTORY_KEY).filter(item => item.profileId !== profileId));
}

export function touchSiteProfile(input: string): BrowserSiteProfile {
  const origin = normalizeWebUrl(input).origin.toLowerCase();
  const id = `origin:${origin}`;
  const profiles = readArray<BrowserSiteProfile>(PROFILES_KEY);
  const now = Date.now();
  const existing = profiles.find(profile => profile.id === id);
  const profile: BrowserSiteProfile = existing
    ? { ...existing, lastUsedAt: now }
    : { id, origin, createdAt: now, lastUsedAt: now };
  writeArray(PROFILES_KEY, [profile, ...profiles.filter(item => item.id !== id)]);
  return profile;
}

export function listSiteProfiles(): BrowserSiteProfile[] {
  return readArray<BrowserSiteProfile>(PROFILES_KEY).sort((a, b) => b.lastUsedAt - a.lastUsedAt);
}
