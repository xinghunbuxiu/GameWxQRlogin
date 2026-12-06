import { randomUUID } from "node:crypto";
import { mkdir } from "node:fs/promises";
import { resolve } from "node:path";
import { chromium, devices, webkit, type Browser, type BrowserContext } from "playwright";

export type DeviceProfile = "android" | "iphone";
export type SessionSummary = {
  sessionId: string;
  profile: DeviceProfile;
  engine: "chromium" | "webkit";
  browserVersion: string;
  createdAt: string;
};

type ActiveSession = SessionSummary & {
  browser: Browser;
  context: BrowserContext;
  artifactDirectory: string;
};

const MAX_ACTIVE_SESSIONS = 8;
const ARTIFACT_ROOT = resolve(process.env.GAMEPILOT_ARTIFACT_DIR ?? "./private-artifacts");

export async function createDeviceContext(browser: Browser, profile: DeviceProfile): Promise<BrowserContext> {
  const descriptor = profile === "android" ? devices["Pixel 7"] : devices["iPhone 13"];
  if (!descriptor) throw new Error(`Playwright device descriptor missing for ${profile}`);
  return browser.newContext({ ...descriptor });
}

export class SessionManager {
  private readonly sessions = new Map<string, ActiveSession>();
  private browserPromises = new Map<"chromium" | "webkit", Promise<Browser>>();

  async create(profile: DeviceProfile): Promise<SessionSummary> {
    if (this.sessions.size >= MAX_ACTIVE_SESSIONS) {
      throw new Error("worker session capacity reached");
    }

    const engine = profile === "android" ? "chromium" : "webkit";
    const browser = await this.getBrowser(engine);
    // Every session receives a new, non-persistent BrowserContext. Contexts are
    // isolated from one another but share the worker's browser process.
    const context = await createDeviceContext(browser, profile);
    const sessionId = randomUUID();
    const artifactDirectory = resolve(ARTIFACT_ROOT, sessionId);

    try {
      await mkdir(artifactDirectory, { recursive: true, mode: 0o700 });
      await context.tracing.start({ screenshots: true, snapshots: true, sources: true });
    } catch (error) {
      await context.close().catch(() => undefined);
      throw error;
    }

    const summary: SessionSummary = {
      sessionId,
      profile,
      engine,
      browserVersion: browser.version(),
      createdAt: new Date().toISOString()
    };
    this.sessions.set(sessionId, { ...summary, browser, context, artifactDirectory });
    return summary;
  }

  async close(sessionId: string): Promise<{ closed: boolean; traceStored?: boolean }> {
    const session = this.sessions.get(sessionId);
    if (!session) return { closed: false };

    // Remove first so a repeated close cannot race and finalize the same trace twice.
    this.sessions.delete(sessionId);
    const tracePath = resolve(session.artifactDirectory, "trace.zip");
    let traceStored = false;
    try {
      await session.context.tracing.stop({ path: tracePath });
      traceStored = true;
    } finally {
      await session.context.close().catch(() => undefined);
    }
    // Never return a host filesystem path to the API caller.
    return { closed: true, traceStored };
  }

  get(sessionId: string): SessionSummary | undefined {
    const session = this.sessions.get(sessionId);
    if (!session) return undefined;
    return {
      sessionId: session.sessionId,
      profile: session.profile,
      engine: session.engine,
      browserVersion: session.browserVersion,
      createdAt: session.createdAt
    };
  }

  async shutdown(): Promise<void> {
    const ids = [...this.sessions.keys()];
    await Promise.all(ids.map(id => this.close(id).catch(() => ({ closed: false }))));
    const resolved = await Promise.allSettled([...this.browserPromises.values()]);
    await Promise.all(resolved.flatMap(result =>
      result.status === "fulfilled" ? [result.value.close().catch(() => undefined)] : []
    ));
    this.browserPromises.clear();
  }

  private getBrowser(engine: "chromium" | "webkit"): Promise<Browser> {
    const existing = this.browserPromises.get(engine);
    if (existing) return existing;
    const pending = (engine === "chromium" ? chromium : webkit).launch({ headless: true });
    this.browserPromises.set(engine, pending);
    pending.catch(() => this.browserPromises.delete(engine));
    return pending;
  }
}
