import assert from "node:assert/strict";
import {after, before, test} from "node:test";
import {readFile} from "node:fs/promises";
import {fileURLToPath} from "node:url";
import {chromium} from "playwright";
import coverage from "istanbul-lib-coverage";
import v8toIstanbul from "v8-to-istanbul";

let browser;
const measure = process.env.DASHBOARD_COVERAGE === "1";
const map = coverage.createCoverageMap({});
before(async () => { browser = await chromium.launch(); });
after(async () => {
  await browser?.close();
  if (!measure) return;
  const metrics = map.getCoverageSummary().toJSON();
  for (const key of ["lines", "functions"]) {
    const {total, pct} = metrics[key];
    console.log("Dashboard " + key + ": " + pct + "% of " + total);
    assert.ok(total > 0 && pct >= 90, key + " coverage below 90%");
  }
});

async function fixture(t, {role = "operator", initial = []} = {}) {
  const context = await browser.newContext({viewport: {width: 1120, height: 800}});
  const page = await context.newPage();
  if (measure) await page.coverage.startJSCoverage({resetOnNavigation: false});
  t.after(async () => {
    try {
      if (!measure) return;
      for (const entry of await page.coverage.stopJSCoverage()) {
        if (new URL(entry.url, "http://dashboard.test").pathname !== "/dashboard.js") continue;
        const path = fileURLToPath(new URL("../../web/dashboard.js", import.meta.url));
        const converter = v8toIstanbul(path, 0, {source: entry.source});
        await converter.load();
        converter.applyCoverage(entry.functions);
        map.merge(converter.toIstanbul());
      }
    } finally { await context.close(); }
  });
  const sessions = structuredClone(initial);
  const state = {commands: [], thumbnails: [], watched: [], privateWatch: false, badList: false,
    blockedRelease: false, revoked: false, lease: null, renewals: 0};
  const frame = await page.screenshot();
  await context.route("http://dashboard.test/**", async route => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    const asset = ({"/": "index.html", "/dashboard.css": "dashboard.css", "/dashboard.js": "dashboard.js"})[path];
    if (asset) {
      const type = asset.endsWith("html") ? "text/html" : asset.endsWith("css") ? "text/css" : "application/javascript";
      return route.fulfill({body: await readFile(new URL("../../web/" + asset, import.meta.url)), contentType: type});
    }
    if (request.headers().authorization !== "Bearer fixture-token" || state.revoked)
      return route.fulfill({status: 401, json: {error: "Invalid access token."}});
    if (path === "/api/whoami") return route.fulfill({json: {role, name: "Test delegate"}});
    if (path === "/api/sessions") {
      if (request.method() === "POST") {
        const item = request.postDataJSON();
        if (sessions.some(s => s.id === item.id)) return route.fulfill({status: 409, json: {error: "Session already exists"}});
        sessions.push({...item, status: "idle", controller: null});
        return route.fulfill({json: item});
      }
      if (state.badList) return route.fulfill({status: 503, json: {error: "Try again later"}});
      return route.fulfill({json: sessions});
    }
    const [, id, op] = path.match(/^\/api\/sessions\/([^/]+)\/(\w+)$/) ?? [];
    const session = sessions.find(s => s.id === id);
    if (!session) return route.fulfill({status: 404, json: {}});
    if (op === "thumbnail" || op === "watch") {
      (op === "thumbnail" ? state.thumbnails : state.watched).push(id);
      if (session.status === "private" && request.headers()["x-session-lease"] !== state.lease)
        return route.fulfill({status: 423});
      if (session.status === "private") state.privateWatch = true;
      return session.status === "idle" ? route.fulfill({status: 204}) : route.fulfill({
        contentType: "image/png", headers: {"X-Frame-Captured-At": String(Math.floor(Date.now() / 1000))}, body: frame,
      });
    }
    if (op === "takeover") {
      session.status = "private";
      session.controller = "Test operator";
      state.lease = "private-test-lease";
      return route.fulfill({json: {lease_id: state.lease, expires_at: 1, max_until: 3}});
    }
    if (!state.lease || request.headers()["x-session-lease"] !== state.lease) return route.fulfill({status: 409, json: {}});
    if (op === "renew") state.renewals++;
    if (op === "release" && state.blockedRelease) return route.fulfill({status: 423, json: {error: "Sign-in still required."}});
    if (op === "action") state.commands.push(request.postDataJSON());
    if (op === "release" || op === "abandon") {
      session.status = op === "release" ? "idle" : "needs_sign_in";
      session.controller = null;
      state.lease = null;
    }
    return route.fulfill({json: {}});
  });
  await page.goto("http://dashboard.test");
  async function connect(value = "fixture-token") {
    await page.getByLabel("Browser sessions access token").fill(value);
    await page.getByRole("button", {name: "Connect", exact: true}).click();
  }
  return {page, sessions, state, connect};
}

const profiles = [
  {id: "active", label: "Active account", status: "active", controller: "Test agent"},
  {id: "idle", label: "Idle account", status: "idle", controller: null},
  {id: "protected", label: "Private account", status: "needs_sign_in", controller: null},
];

test("connects, handles errors, filters profiles and suppresses private thumbnails", async t => {
  const {page, connect, sessions, state} = await fixture(t, {initial: profiles});
  await connect("wrong");
  await page.getByText("Invalid access token.").waitFor();
  await connect();
  await page.locator(".preview img").waitFor();
  assert.equal(await page.locator(".card h2").first().textContent(), "Private account");
  assert.ok(!state.thumbnails.includes("protected"));
  await page.getByRole("searchbox").fill("unknown");
  await page.getByText("No matching sessions.").waitFor();
  await page.getByRole("searchbox").fill("Active");
  await page.locator(".card img").waitFor();
  sessions[0].status = "private";
  await page.getByText("Preview hidden").waitFor();
  assert.equal(await page.locator(".card img").count(), 0);
  await page.getByRole("button", {name: "Disconnect"}).click();
  await page.getByLabel("Browser sessions access token").waitFor();
  assert.equal(await page.locator(".card").count(), 0);
});

test("agent watches on mobile while operator controls remain unavailable", async t => {
  const {page, connect, state} = await fixture(t, {role:"agent", initial:profiles});
  await page.setViewportSize({width: 360, height: 740});
  await page.goto("http://dashboard.test/#/sessions/active");
  await connect();
  await page.getByAltText("Browser viewport").waitFor();
  await page.getByAltText("Browser viewport").click();
  assert.equal(state.commands.length, 0);
  assert.equal(await page.getByRole("button", {name: "Take control"}).count(), 0);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await page.getByRole("link", {name: "All sessions"}).click();
  await page.getByRole("heading", {name: "Active account"}).waitFor();
  assert.equal(await page.getByRole("button", {name: "New session"}).count(), 0);
});

test("operator creates a profile and explicitly takes and releases control", async t => {
  const {page, connect, state, sessions} = await fixture(t);
  await connect();
  await page.getByText("No sessions connected.").waitFor();
  await page.getByRole("button", {name: "New session"}).click();
  await page.getByLabel("Account name").fill("Example account");
  await page.getByLabel("Session ID").fill("example");
  await page.getByLabel("Starting page").fill("https://example.com");
  await page.getByText("Scheduled checks").click();
  await page.getByLabel("Interval in seconds").fill("120");
  await page.getByLabel("Signed-in element").fill("main");
  await page.getByRole("button", {name:"Create session"}).click();
  await page.getByRole("heading", {name:"Example account"}).waitFor();
  assert.equal(sessions[0].refresh_seconds, 120);
  await page.getByRole("button", {name:"Take control"}).click();
  const image = page.getByAltText("Browser viewport");
  await image.waitFor();
  assert.ok(state.privateWatch);
  await image.click();
  await page.getByLabel("Type into the browser").fill("test text");
  await page.getByRole("button", {name:"Send text"}).click();
  await page.getByRole("button", {name:"Tab", exact:true}).click();
  await page.getByRole("button", {name:"Enter", exact:true}).click();
  await t.waitFor(() => assert.equal(state.commands.length, 4));
  assert.deepEqual(state.commands.map(c => c.action), ["pointer","text","key","key"]);
  assert.equal(await page.getByLabel("Type into the browser").inputValue(), "");
  state.blockedRelease = true;
  await page.getByRole("button",{name:"Release control"}).click();
  await page.getByText("The signed-in page is not ready.", {exact:false}).waitFor();
  assert.ok(state.lease);
  state.blockedRelease = false;
  await page.getByRole("button",{name:"Release control"}).click();
  await page.getByText("Watch only").waitFor();
  assert.equal(state.lease, null);
  await page.getByRole("button", {name:"Take control"}).click();
  await page.getByRole("button", {name:"Release control"}).waitFor();
  await page.getByRole("link", {name:"All sessions"}).click();
  await t.waitFor(() => assert.equal(state.lease, null));
});

test("recovers previews after a service interruption and disconnects a revoked account", async t => {
  const {page, connect, state} = await fixture(t, {initial: profiles});
  await connect();
  await page.locator(".card img").waitFor();
  state.badList = true;
  await page.getByText("Try again later").waitFor();
  assert.equal(await page.locator(".card img").count(), 0);
  state.badList = false;
  await page.locator(".card img").waitFor();
  assert.equal(await page.getByText("Try again later").count(), 0);
  state.revoked = true;
  await page.getByRole("heading", {name: "Connect"}).waitFor();
  assert.equal(await page.locator(".card").count(), 0);
});

test("renews private control and responds to expired control while sending input", async t => {
  const {page, connect, state} = await fixture(t, {initial: profiles});
  await page.clock.install();
  await connect();
  await page.getByRole("link").filter({hasText: "Private account"}).click();
  await page.getByRole("button", {name: "Take control"}).click();
  const image = page.getByAltText("Browser viewport");
  await image.waitFor();
  await page.clock.fastForward(20500);
  await t.waitFor(() => assert.equal(state.renewals, 1));
  await image.click();
  await page.keyboard.press("a");
  await page.keyboard.press("ArrowDown");
  await page.mouse.wheel(0, 72);
  await t.waitFor(() => assert.deepEqual(state.commands.map(c => c.action), ["pointer", "text", "key", "scroll"]));
  state.lease = null;
  await page.getByRole("button", {name: "Tab", exact: true}).click();
  await page.getByText("Watch only").waitFor();
  assert.equal(await page.getByAltText("Browser viewport").count(), 0);
});
