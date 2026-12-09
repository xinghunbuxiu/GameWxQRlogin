export const oauthScope = Object.freeze({
  sessionsRead: "browser.sessions.read",
  sessionsCreate: "browser.sessions.create",
  sessionsControl: "browser.sessions.control",
  sessionsClose: "browser.sessions.close",
  artifactsRead: "browser.artifacts.read"
});

export const oauthScopes = Object.freeze(Object.values(oauthScope));

export function isSupportedOAuthScope(value) {
  return oauthScopes.includes(value);
}
