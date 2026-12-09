import { createHash, randomBytes } from "node:crypto";

const authorizationCodeLifetimeSeconds = 300;
const supportedScopes = new Set([
  "browser.sessions.read",
  "browser.sessions.create",
  "browser.sessions.control",
  "browser.sessions.close",
  "browser.artifacts.read"
]);

function hash(value) {
  return createHash("sha256").update(value, "utf8").digest();
}

function validResource(value) {
  if (typeof value !== "string" || value.length > 2048) return false;
  try {
    const uri = new URL(value);
    return uri.protocol === "https:" && !uri.username && !uri.password && !uri.search && !uri.hash;
  } catch { return false; }
}

function validateAuthorizationRequest(input, client) {
  if (input.responseType !== "code") throw new Error("unsupported_response_type");
  if (typeof input.redirectUri !== "string" || !client.redirect_uris.includes(input.redirectUri)) {
    throw new Error("invalid_redirect_uri");
  }
  if (typeof input.state !== "string" || input.state.length < 16 || input.state.length > 512) {
    throw new Error("invalid_state");
  }
  if (typeof input.codeChallenge !== "string" || !/^[A-Za-z0-9_-]{43}$/.test(input.codeChallenge)
      || input.codeChallengeMethod !== "S256") {
    throw new Error("invalid_code_challenge");
  }
  const scopes = [...new Set(String(input.scope ?? "").split(" ").filter(Boolean))];
  if (!scopes.length || scopes.some(scope => !supportedScopes.has(scope) || !client.allowed_scopes.includes(scope))) {
    throw new Error("invalid_scope");
  }
  if (!validResource(input.resource) || !client.allowed_resources.includes(input.resource)) {
    throw new Error("invalid_target");
  }
  if (input.nonce !== undefined && (typeof input.nonce !== "string" || input.nonce.length > 512)) {
    throw new Error("invalid_request");
  }
  return { scopes, redirectUri: input.redirectUri, state: input.state, codeChallenge: input.codeChallenge, nonce: input.nonce ?? null, resource: input.resource };
}

export function createOAuthAuthorizationStore(pool) {
  return {
    async getActiveClient(clientId) {
      const result = await pool.query(
        "SELECT id, client_name, client_type, redirect_uris, allowed_scopes, allowed_resources, status FROM oauth_clients WHERE id = $1 AND status = 'active'",
        [clientId]
      );
      return result.rows[0] ?? null;
    },

    validateRequest(input, client) {
      if (!client || client.status !== "active") throw new Error("invalid_client");
      return validateAuthorizationRequest(input, client);
    },

    async getConsent(userId, clientId) {
      const result = await pool.query(
        "SELECT scopes FROM oauth_consents WHERE user_id = $1 AND client_id = $2 AND revoked_at IS NULL",
        [userId, clientId]
      );
      return result.rows[0]?.scopes ?? [];
    },

    async grantConsent({ userId, clientId, scopes, actorUserId }) {
      const connection = await pool.connect();
      try {
        await connection.query("BEGIN");
        await connection.query(
          `INSERT INTO oauth_consents (user_id, client_id, scopes, granted_at, revoked_at)
           VALUES ($1, $2, $3, now(), NULL)
           ON CONFLICT (user_id, client_id) DO UPDATE
             SET scopes = EXCLUDED.scopes, granted_at = now(), revoked_at = NULL`,
          [userId, clientId, scopes]
        );
        await connection.query(
          "INSERT INTO security_audit_events (actor_user_id, client_id, event_type, subject_type, subject_id, outcome, metadata) VALUES ($1, $2, 'oauth.consent.granted', 'oauth_consent', $4::text, 'success', $3::jsonb)",
          [actorUserId, clientId, JSON.stringify({ scopes }), actorUserId]
        );
        await connection.query("COMMIT");
      } catch (error) {
        await connection.query("ROLLBACK");
        throw error;
      } finally { connection.release(); }
    },

    async issueAuthorizationCode({ clientId, userId, redirectUri, scopes, resource, codeChallenge, nonce }) {
      const code = randomBytes(32).toString("base64url");
      await pool.query(
        `INSERT INTO oauth_authorization_codes
          (code_hash, client_id, user_id, redirect_uri, scopes, resource,
           code_challenge, code_challenge_method, nonce, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'S256', $8, now() + ($9 * interval '1 second'))`,
        [hash(code), clientId, userId, redirectUri, scopes, resource, codeChallenge, nonce, authorizationCodeLifetimeSeconds]
      );
      return { code, expiresIn: authorizationCodeLifetimeSeconds };
    }
  };
}
