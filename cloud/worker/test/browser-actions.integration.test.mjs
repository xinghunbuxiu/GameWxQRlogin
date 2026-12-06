import assert from "node:assert/strict";
import { createServer } from "node:http";
import { after, test } from "node:test";
import { SessionManager } from "../dist/session-manager.js";

const html = `<!doctype html>
<html><head><title>GamePilot integration fixture</title></head>
<body>
  <form>
    <label>Email <input id="email" type="text"></label>
    <label>Code <input id="code" type="text"></label>
    <label>Choice <select id="choice"><option value="one">One</option><option value="two">Two</option></select></label>
    <button id="continue" type="button">Continue</button>
    <p id="result" role="status">Not started</p>
    <div style="height:1600px"></div>
    <div id="below">Below the fold</div>
  </form>
  <script>
    document.querySelector("#continue").addEventListener("click", () => {
      document.querySelector("#result").textContent = "continued";
    });
  </script>
</body></html>`;

const server = createServer((_req, res) => {
  res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
  res.end(html);
});
await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
const address = server.address();
if (!address || typeof address === "string") throw new Error("fixture server failed to bind");
const fixtureUrl = `http://127.0.0.1:${address.port}/`;

after(async () => {
  await new Promise(resolve => server.close(resolve));
});

test("real browser navigation, structured actions and JPEG screenshot work end-to-end", { timeout: 120_000 }, async () => {
  // This validator is deliberately test-only: production retains HTTPS/public-DNS validation.
  const testOnlyValidator = async input => ({ ok: true, url: new URL(input) });
  const manager = new SessionManager(testOnlyValidator);
  let session;
  try {
    session = await manager.create("android");
    const navigation = await manager.navigate(session.sessionId, fixtureUrl);
    assert.equal(navigation.outcome, "success");
    assert.equal(navigation.screenshotAvailable, true);

    const secondNavigation = await manager.navigate(session.sessionId, fixtureUrl + "second");
    assert.equal(secondNavigation.outcome, "success");
    const back = await manager.traverseHistory(session.sessionId, "back");
    assert.equal(back.outcome, "success");
    assert.match(back.url, /127\.0\.0\.1:\d+\/$/);
    const forward = await manager.traverseHistory(session.sessionId, "forward");
    assert.equal(forward.outcome, "success");
    assert.match(forward.url, /\/second$/);

    const actions = [
      { type: "fill", selector: "#email", value: "user@example.invalid" },
      { type: "type", selector: "#code", value: "1234" },
      { type: "select", selector: "#choice", value: "two" },
      { type: "scroll", selector: "#below" },
      { type: "wheel", deltaX: 0, deltaY: -600 },
      { type: "wait", selector: "#result" },
      { type: "press", selector: "#code", value: "Enter" },
      { type: "click_at", x: 20, y: 20 },
      { type: "drag", x: 10, y: 10, toX: 40, toY: 40 },
      { type: "click", selector: "#continue" }
    ];
    for (const action of actions) {
      const event = await manager.executeAction(session.sessionId, action);
      assert.equal(event.outcome, "success", `${action.type} should execute in Chromium`);
      assert.equal(event.action, action.type);
    }

    const events = manager.listEvents(session.sessionId);
    assert.equal(events?.length, 14);
    assert.deepEqual(events?.slice(4).map(event => event.action), actions.map(action => action.type));

    const screenshot = await manager.screenshot(session.sessionId);
    assert.ok(screenshot.length > 4);
    assert.equal(screenshot[0], 0xff);
    assert.equal(screenshot[1], 0xd8);
  } finally {
    if (session) await manager.close(session.sessionId);
    await manager.shutdown();
  }
});
