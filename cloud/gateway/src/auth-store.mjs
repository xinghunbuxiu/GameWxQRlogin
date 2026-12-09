import { createHash, randomBytes, scrypt as scryptCallback, timingSafeEqual, randomUUID } from "node:crypto";
import { promisify } from "node:util";

const scrypt = promisify(scryptCallback);
const passwordBytes = 64;
const sessionLifetimeMs = 8 * 60 * 60 * 1000;

function digest(value) {
  return createHash("sha256").update(value, "utf8").digest();
}

async function hashPassword(password) {
  const salt = randomBytes(16);
  const derived = await scrypt(password, salt, passwordBytes, { N: 16384, r: 8, p: 1, maxmem: 64 * 1024 * 1024 });
  return `scrypt$16384$8$1$${salt.toString("base64url")}$${Buffer.from(derived).toString("base64url")}`;
}

async function verifyPassword(password, encoded) {
  const [algorithm, n, r, p, saltValue, hashValue] = String(encoded).split("$");
  if (algorithm !== "scrypt" || n !== "16384" || r !== "8" || p !== "1" || !saltValue || !hashValue) return false;
  const salt = Buffer.from(saltValue, "base64url");
  const expected = Buffer.from(hashValue, "base64url");
  if (salt.length !== 16 || expected.length !== passwordBytes) return false;
  const derived = Buffer.from(await scrypt(password, salt, expected.length, { N: 16384, r: 8, p: 1, maxmem: 64 * 1024 * 1024 }));
  return timingSafeEqual(derived, expected);
}

export function createAuthStore(pool) {
  return {
    async bootstrapAdministrator(username, password) {
      const client = await pool.connect();
      try {
        await client.query("BEGIN");
        await client.query("SELECT pg_advisory_xact_lock($1)", [781204992]);
        const existing = await client.query("SELECT id FROM app_users LIMIT 1");
        if (existing.rowCount === 0) {
          if (!username || typeof password !== "string" || password.length < 12 || password.length > 1024) {
            throw new Error("First startup requires LIXH_BROWSER_BOOTSTRAP_USERNAME and a 12-1024 character LIXH_BROWSER_BOOTSTRAP_PASSWORD");
          }
          const passwordHash = await hashPassword(password);
          await client.query(
            "INSERT INTO app_users (id, username, password_hash) VALUES ($1, $2, $3)",
            [randomUUID(), username, passwordHash]
          );
        }
        await client.query("COMMIT");
      } catch (error) {
        await client.query("ROLLBACK");
        throw error;
      } finally {
        client.release();
      }
      const count = await pool.query("SELECT count(*)::int AS count FROM app_users WHERE status = 'active'");
      if (count.rows[0].count === 0) throw new Error("No active Gateway administrator exists");
    },

    async authenticate(username, password) {
      const result = await pool.query(
        "SELECT id, username, password_hash FROM app_users WHERE username = $1 AND status = 'active'",
        [username]
      );
      if (!result.rowCount || !await verifyPassword(password, result.rows[0].password_hash)) return null;
      const user = result.rows[0];
      await pool.query("UPDATE app_users SET last_login_at = now() WHERE id = $1", [user.id]);
      return { id: user.id, username: user.username };
    },

    async createSession(userId) {
      const token = randomBytes(32).toString("base64url");
      const expiresAt = new Date(Date.now() + sessionLifetimeMs);
      await pool.query(
        "INSERT INTO gateway_login_sessions (id, user_id, session_hash, expires_at) VALUES ($1, $2, $3, $4)",
        [randomUUID(), userId, digest(token), expiresAt]
      );
      return { token, expiresAt };
    },

    async findSession(token) {
      if (!token) return null;
      const result = await pool.query(
        `SELECT u.id, u.username
         FROM gateway_login_sessions s
         JOIN app_users u ON u.id = s.user_id
         WHERE s.session_hash = $1
           AND s.revoked_at IS NULL
           AND s.expires_at > now()
           AND u.status = 'active'`,
        [digest(token)]
      );
      if (!result.rowCount) return null;
      await pool.query(
        "UPDATE gateway_login_sessions SET last_seen_at = now() WHERE session_hash = $1",
        [digest(token)]
      );
      return { id: result.rows[0].id, username: result.rows[0].username };
    },

    async revokeSession(token) {
      if (!token) return;
      await pool.query(
        "UPDATE gateway_login_sessions SET revoked_at = now() WHERE session_hash = $1 AND revoked_at IS NULL",
        [digest(token)]
      );
    }
  };
}

export const authSessionLifetimeSeconds = Math.floor(sessionLifetimeMs / 1000);
