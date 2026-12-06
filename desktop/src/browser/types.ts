export type BrowserProfileId = string;
export type BrowserTabId = string;

export interface BrowserBookmark {
  id: string;
  title: string;
  url: string;
  createdAt: number;
}

export interface BrowserHistoryEntry {
  id: string;
  title: string;
  url: string;
  visitedAt: number;
  profileId: BrowserProfileId;
}

export interface BrowserSiteProfile {
  id: BrowserProfileId;
  origin: string;
  createdAt: number;
  lastUsedAt: number;
}

export interface BrowserTab {
  id: BrowserTabId;
  url: string;
  title: string;
  profileId: BrowserProfileId;
  private: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  loading: boolean;
}

export interface BrowserSharePayload {
  title: string;
  url: string;
}

export type BrowserNavigationTarget =
  | { kind: "web"; url: string }
  | { kind: "external"; url: string }
  | { kind: "blocked"; reason: string };

export interface OAuthHandoff {
  state: string;
  tabId: BrowserTabId;
  redirectUri: string;
  createdAt: number;
}
