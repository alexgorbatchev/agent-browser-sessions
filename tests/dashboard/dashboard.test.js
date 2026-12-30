import assert from "node:assert/strict";
import {after, before, test} from "node:test";
import {glob, readFile} from "node:fs/promises";
import {fileURLToPath} from "node:url";
import {chromium} from "playwright";
import coverage from "istanbul-lib-coverage";
import v8toIstanbul from "v8-to-istanbul";

let browser;
const measure = process.env.DASHBOARD_COVERAGE === "1";
const map = coverage.createCoverageMap({});
const output = process.env.DASHBOARD_OUT ?? fileURLToPath(new URL("../../web", import.meta.url));
const sourceMap = measure ? JSON.parse(await readFile(output + "/dashboard.js.map")) : null;
const dashboard = fileURLToPath(new URL("../../dashboard/", import.meta.url));
const frame = await readFile(new URL("fixtures/thumbnail.png", import.meta.url));
before(async () => { browser = await chromium.launch(); });
after(async () => {
  await browser?.close();
  if (!measure) return;
  const sources = [];
  for await (const path of glob("src/**/*.{ts,tsx}", {cwd: dashboard, exclude: ["**/stories/**", "**/types.ts", "**/*.d.ts"]})) {
    sources.push(dashboard + path);
  }
  assert.ok(sources.length > 0);
  assert.deepEqual(map.files().sort(), sources.sort());
  const metrics = map.getCoverageSummary().toJSON();
  for (const key of ["lines", "functions"]) {
    const {total, pct} = metrics[key];
    console.log("Dashboard " + key + ": " + pct + "% of " + total);
    assert.ok(total > 0 && pct >= 90, key + " coverage below 90%");
  }
});

async function frameReceivesInput(page) {
  return page.locator("#desktop").evaluate(frame => {
    const box = frame.getBoundingClientRect();
    return document.elementFromPoint(innerWidth / 2, box.y + 20) === frame;
  });
}

async function menuAction(page, name) {
  await page.getByRole("button", {name: "More actions"}).click();
  await page.getByRole("menuitem", {name}).click();
}

async function fixture(t, {
  role = "operator", initial = [], signIn = "", gateway = Boolean(signIn), timezoneId,
  onTakeover, clock = false,
} = {}) {
  const context = await browser.newContext({viewport: {width: 1280, height: 800}, timezoneId});
  const page = await context.newPage();
  const violations = [];
  await page.exposeFunction("reportViolation", directive => violations.push(directive));
  await page.addInitScript(() => {
    if (self === top) addEventListener("securitypolicyviolation", e => window.reportViolation(e.effectiveDirective));
  });
  if (clock) await page.clock.install();
  if (measure) await page.coverage.startJSCoverage({resetOnNavigation: false});
  t.after(async () => {
    try {
      if (!measure) return;
      for (const entry of await page.coverage.stopJSCoverage()) {
        if (new URL(entry.url, "http://dashboard.test").pathname !== "/dashboard.js") continue;
        const converter = v8toIstanbul(dashboard + "dashboard.js", 0, {
          source: entry.source, sourceMap: {sourcemap: sourceMap},
        }, path => !path.startsWith("src/") && !path.startsWith(dashboard + "src/"));
        await converter.load();
        converter.applyCoverage(entry.functions);
        map.merge(converter.toIstanbul());
      }
    } finally {
      await context.close();
      assert.deepEqual(violations, [], "Dashboard must work under the broker's content security policy");
    }
  });
  const sessions = structuredClone(initial);
  const state = {
    commands: [], changes: [], thumbnails: [], watchStarts: [], desktopLoads: 0, watchLoads: 0,
    badList: false, blockedRelease: false, revoked: false, lease: null, watchTicket: null,
    auditRequests: [], auditError: 0, auditPage: {events: [], next_before: null},
    renewals: 0, takeovers: 0, badAuth: false, releaseResult: null,
  };
  await context.route("http://dashboard.test/**", async route => {
    const request = route.request();
    const rawPath = new URL(request.url()).pathname;
    const viaGateway = rawPath.startsWith("/sign-in/api/") || rawPath.startsWith("/sign-in/watch/");
    if (viaGateway && !gateway) return route.fulfill({status: 404, json: {}});
    const path = viaGateway ? rawPath.slice("/sign-in".length) : rawPath;
    if (/^\/fonts\/(index\.css|files\/[\w-]+\.woff2)$/.test(path)) {
      return route.fulfill({body: await readFile(output + path), contentType: path.endsWith(".css") ? "text/css" : "font/woff2"});
    }
    const asset = ({"/": "index.html", ["/sign-in/" + signIn]: "index.html", "/dashboard.css": "dashboard.css", "/dashboard.js": "dashboard.js"})[path];
    if (asset) {
      const type = asset.endsWith("html") ? "text/html" : asset.endsWith("css") ? "text/css" : "application/javascript";
      const file = asset === "index.html" ? new URL("../../web/index.html", import.meta.url) : output + path;
      const headers = asset === "index.html" ? {
        "Content-Security-Policy": "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' blob:; connect-src 'self'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'",
      } : {};
      return route.fulfill({body: await readFile(file), contentType: type, headers});
    }
    if (path.startsWith("/desktop/")) {
      assert.equal(request.headers().authorization, undefined);
      assert.ok(state.lease);
      state.desktopLoads++;
      return route.fulfill({body: "<main>Remote browser</main>", contentType: "text/html"});
    }
    if (path.startsWith("/watch/") && request.method() === "GET") {
      assert.equal(request.headers().authorization, undefined);
      assert.ok(state.watchTicket);
      state.watchLoads++;
      return route.fulfill({body: "<main>Read-only live browser</main>", contentType: "text/html"});
    }
    if (viaGateway) assert.equal(request.headers().authorization, undefined);
    if ((!viaGateway && request.headers().authorization !== "Bearer fixture-token") || state.revoked)
      return route.fulfill({status: 401, json: {error: "Invalid access token."}});
    if (path === "/api/whoami") {
      if (state.badAuth) return route.fulfill({status: 503, json: {error: "Try again later"}});
      return route.fulfill({json: {role, name: "Test delegate"}});
    }
    if (path === "/api/audit") {
      const filters = Object.fromEntries(new URL(request.url()).searchParams);
      state.auditRequests.push(filters);
      if (state.auditError) return route.fulfill({status: state.auditError, json: {error: "Audit unavailable"}});
      const page = filters.before
        ? {events: [state.auditPage.events[0]], next_before: null}
        : state.auditPage;
      return route.fulfill({json: page});
    }
    if (path === "/api/sessions") {
      if (request.method() === "POST") {
        const item = request.postDataJSON();
        if (sessions.some(s => s.id === item.id)) return route.fulfill({status: 409, json: {error: "Session already exists"}});
        sessions.push({
          ...item,
          status: "idle",
          controller: null,
          browser_running: false,
          control_mode: "none",
          sign_in_state: "unverified",
          check_state: item.refresh_seconds > 0 ? "active" : item.ready_selector ? "paused" : "unconfigured",
          check_verified: false,
        });
        return route.fulfill({json: item});
      }
      await state.waitForList;
      if (state.badList) return route.fulfill({status: 503, json: {error: "Try again later"}});
      return route.fulfill({json: sessions});
    }
    const [, watchId] = path.match(/^\/watch\/([^/]+)\/ticket$/) ?? [];
    const [, id, op] = watchId ? [null, watchId, "watch-ticket"] :
      path.match(/^\/api\/sessions\/([^/]+)(?:\/([\w-]+))?$/) ?? [];
    const session = sessions.find(s => s.id === id);
    if (!session) return route.fulfill({status: 404, json: {}});
    if (!op && request.method() === "PATCH") {
      assert.ok(Object.keys(request.postDataJSON()).length > 0);
      assert.equal(role, "operator");
      if (session.control_mode !== "none") return route.fulfill({status: 409, json: {error: "Session busy"}});
      Object.assign(session, request.postDataJSON());
    }
    if (!op) return route.fulfill({json: session});
    if (op === "lifecycle") {
      assert.equal(request.method(), "POST");
      assert.equal(role, "operator");
      const {action} = request.postDataJSON();
      state.changes.push({id, action, viaGateway});
      if (session.control_mode !== "none" || state.changeConflict) {
        return route.fulfill({status: 409, json: {error: "Session busy"}});
      }
      if (action === "pause" || action === "resume") session.paused = action === "pause";
      if (action === "archive" || action === "restore") session.archived = action === "archive";
      session.status = session.archived ? "archived" : session.paused ? "paused" : "idle";
      session.browser_running = false;
      session.check_state = !session.ready_selector ? "unconfigured" :
        session.archived || session.paused || !session.refresh_seconds ? "paused" : "active";
      state.watchTicket = null;
      return route.fulfill({json: session});
    }
    if (op === "thumbnail") {
      state.thumbnails.push(id);
      if (session.status === "private" || (session.status === "needs_sign_in" && role !== "operator"))
        return route.fulfill({status: 423});
      return session.status === "idle" ? route.fulfill({status: 204}) : route.fulfill({
        contentType: "image/png", headers: {"X-Frame-Captured-At": String(Math.floor(Date.now() / 1000))}, body: frame,
      });
    }
    if (op === "watch-ticket") {
      state.watchStarts.push(id);
      if (session.status === "private" || (session.status === "needs_sign_in" && role !== "operator"))
        return route.fulfill({status: 423, json: {error: "session requires private operator control"}});
      const running = session.browser_running ?? (session.status !== "idle");
      if (!running && !(session.status === "needs_sign_in" && role === "operator"))
        return route.fulfill({status: 204});
      state.watchTicket = "watch-ticket-" + id;
      return route.fulfill({json: {url: "/watch/" + id + "/", expires_at: Math.floor(Date.now() / 1000) + 90}});
    }
    if (op === "takeover") {
      state.takeovers++;
      if (await onTakeover?.(route, state.takeovers)) return;
      session.status = "private";
      session.controller = "Test operator";
      session.browser_running = true;
      session.control_mode = "private";
      session.sign_in_state = "needs_sign_in";
      state.lease = "private-test-lease";
      state.watchTicket = null;
      return route.fulfill({json: {lease_id: state.lease, expires_at: 1, max_until: 3}});
    }
    if (!state.lease || request.headers()["x-session-lease"] !== state.lease) return route.fulfill({status: 409, json: {error: "invalid, expired or superseded lease"}});
    if (op === "renew") {
      state.renewals++;
      if (state.renewResponse) await state.renewResponse;
      if (!state.lease) return route.fulfill({status: 409, json: {error: "invalid, expired or superseded lease"}});
    }
    if (op === "release" && state.blockedRelease) return route.fulfill({status: 423, json: {error: "Sign-in still required."}});
    if (op === "action") state.commands.push(request.postDataJSON());
    if (op === "release" || op === "abandon") {
      session.status = op === "release" ? "idle" : "needs_sign_in";
      session.controller = null;
      session.control_mode = "none";
      if (op === "release") {
        session.sign_in_state = state.releaseResult?.sign_in_state ?? (session.check_verified ? "verified" : "unverified");
        session.last_check_result = state.releaseResult?.last_check_result ?? (session.check_verified ? "verified" : "handoff_unverified");
        session.last_checked = Math.floor(Date.now() / 1000);
        if (session.sign_in_state === "verified") session.last_synced = session.last_checked;
      } else {
        session.sign_in_state = "needs_sign_in";
      }
      state.lease = null;
      if (op === "release" && state.releaseResponse) await state.releaseResponse();
    }
    return route.fulfill({json: session});
  });
  await page.goto("http://dashboard.test" + (signIn ? "/sign-in/" + signIn : ""));
  async function connect(value = "fixture-token") {
    await page.getByLabel("Browser sessions access token").fill(value);
    await page.getByRole("button", {name: "Connect", exact: true}).click();
  }
  return {page, sessions, state, connect};
}

const profiles = [
  {
    id: "active", label: "Active account", url: "https://example.com/account",
    status: "active", controller: "Test agent", browser_running: true,
    control_mode: "agent", sign_in_state: "verified", check_state: "paused_for_control",
    check_verified: true, refresh_seconds: 900, ready_selector: "#account",
    last_checked: 1700000000, last_synced: 1700000000, last_check_result: "verified",
  },
  {
    id: "idle", label: "Idle account", url: "https://example.com/",
    status: "idle", controller: null, browser_running: false,
    control_mode: "none", sign_in_state: "unverified", check_state: "unconfigured",
    check_verified: false, refresh_seconds: 0, ready_selector: "",
  },
  {
    id: "protected", label: "Private account", url: "https://example.com/login",
    status: "needs_sign_in", controller: null, browser_running: true,
    control_mode: "none", sign_in_state: "needs_sign_in", check_state: "unconfigured",
    check_verified: false, refresh_seconds: 0, ready_selector: "",
  },
];

test("the first session request distinguishes loading, an unavailable service and a confirmed empty list", async t => {
  const {page, state, connect} = await fixture(t, {clock: true});
  const first = Promise.withResolvers();
  state.waitForList = first.promise;
  state.badList = true;
  await connect();
  await page.getByText("Loading sessions…", {exact: true}).waitFor({timeout: 2500});
  assert.equal(await page.getByText("No sessions connected.").count(), 0);
  assert.equal(await page.locator("#summary").count(), 0);
  first.resolve();
  const alert = page.getByRole("alert");
  await alert.getByText("Couldn’t load sessions").waitFor();
  assert.match(await alert.textContent(), /503.*Retrying automatically/);
  assert.equal(await page.getByText("Try again later").count(), 0);
  assert.equal(await page.getByText("Loading sessions…").count(), 0);
  assert.equal(await page.getByText("No sessions connected.").count(), 0);
  state.badList = false;
  await page.clock.fastForward(1100);
  await page.getByText("No sessions connected.").waitFor();
  assert.equal(await page.getByText("Loading sessions…").count(), 0);
});

test("a new session shows loading while the list catches up and recovers from a failed refresh", async t => {
  const {page, state, connect} = await fixture(t, {clock: true});
  await connect();
  await page.getByText("No sessions connected.").waitFor();
  const first = Promise.withResolvers();
  state.waitForList = first.promise;
  state.badList = true;
  await page.getByRole("button", {name: "New session"}).click();
  await page.getByLabel("Account name").fill("New browser");
  await page.getByLabel("Session ID").fill("new-browser");
  await page.getByLabel("Starting page").fill("https://example.com");
  await page.getByRole("button", {name: "Create session"}).click();
  const title = page.locator("#stage-title");
  await title.waitFor();
  assert.equal(await title.textContent(), "Loading session…");
  first.resolve();
  await page.getByRole("alert").filter({hasText: /503.*Retrying automatically/}).waitFor();
  assert.equal(await page.getByRole("alert").count(), 1);
  assert.equal(await page.getByText("Try again later").count(), 0);
  assert.equal(await title.textContent(), "Session unavailable");
  assert.equal(await page.getByLabel("Connecting").count(), 0);
  state.badList = false;
  await page.clock.fastForward(1100);
  await page.getByRole("heading", {name: "New browser"}).waitFor();
  assert.equal(await title.textContent(), "No active browser");
});

test("session cards show access and refresh times in the browser's local time and update on polling", async t => {
  const access = "2026-01-02T07:05:00.000Z";
  const refresh = "2026-07-05T07:07:00.000Z";
  const {page, connect, sessions} = await fixture(t, {
    timezoneId: "America/Los_Angeles",
    initial: [{...profiles[1], last_accessed: Date.parse(access) / 1000}],
  });
  await connect();
  const card = page.getByRole("link").filter({hasText: "Idle account"});
  await card.getByText("Last accessed", {exact: true}).waitFor();
  await card.getByText("Last refreshed", {exact: true}).waitFor();
  assert.equal(await card.getByText("2026-01-01 23:05").getAttribute("datetime"), access);
  assert.equal(await card.getByText("No record", {exact: true}).filter({visible: true}).count(), 1);
  sessions[0].last_refreshed = Date.parse(refresh) / 1000;
  const updated = card.getByText("2026-07-05 00:07");
  await updated.waitFor();
  assert.equal(await updated.getAttribute("datetime"), refresh);
  assert.equal(await card.getByText("No record", {exact: true}).filter({visible: true}).count(), 0);
  assert.equal(await card.getByText("2026-01-01 23:05").count(), 1);
});

test("session screenshots fill their card without cropping on desktop and mobile", async t => {
  const {page, connect} = await fixture(t, {initial: profiles});
  await connect();
  const preview = page.getByRole("link").filter({hasText: "Active account"}).locator("img");
  await preview.waitFor();
  for (const width of [1280, 390, 320]) {
    await page.setViewportSize({width, height: 844});
    await page.waitForFunction(() => document.documentElement.scrollWidth <= innerWidth, null, {timeout: 10000});
    await t.waitFor(async () => {
      const size = await preview.evaluate(image => ({
        width: image.clientWidth, height: image.clientHeight, ratio: image.naturalWidth / image.naturalHeight,
      }));
      assert.ok(size.width >= Math.min(300, width - 80), `unreadable ${size.width}px preview at ${width}px`);
      assert.ok(Math.abs(size.width / size.height - size.ratio) < 0.03);
    });
  }
});

test("operator previews a session awaiting sign-in, watches live via full-viewport Selkies, and loses previews during private control", async t => {
  const {page, connect, sessions, state} = await fixture(t, {initial: profiles});
  await connect("wrong");
  await page.getByText("Invalid access token.").waitFor();
  await connect();
  const signIn = page.getByRole("link").filter({hasText: "Private account"});
  await signIn.locator("img").waitFor();
  assert.ok(state.thumbnails.includes("protected"));
  await signIn.click();
  await page.frameLocator("#desktop").getByText("Read-only live browser").waitFor();
  assert.ok(state.watchStarts.includes("protected"));
  assert.equal(state.takeovers, 0);
  const viewerBox = await page.locator("#desktop").boundingBox();
  assert.ok(viewerBox.height >= 720, `expected full-viewport height, got ${viewerBox.height}`);
  assert.ok(await page.evaluate(() => document.documentElement.scrollHeight <= innerHeight));
  await page.getByRole("button", {name: "Status"}).click();
  await page.locator("#status-panel").getByText("Sign-in required").waitFor();
  await page.getByRole("link", {name: "All sessions"}).click();
  await page.getByRole("searchbox").fill("unknown");
  await page.getByText("No matching sessions.").waitFor();
  await page.getByRole("searchbox").fill("Active");
  await page.getByTestId("SessionCard").locator("img").waitFor();
  sessions[0].status = "private";
  await page.getByText("Locked in private control").waitFor();
  assert.equal(await page.getByTestId("SessionCard").locator("img").count(), 0);
  await page.getByRole("button", {name: "Disconnect"}).click();
  await page.getByLabel("Browser sessions access token").waitFor();
  assert.equal(await page.getByTestId("SessionCard").count(), 0);
});

test("agent watches on mobile via read-only Selkies while operator controls and private sign-in remain unavailable", async t => {
  const {page, connect, state} = await fixture(t, {role: "agent", initial: profiles});
  await page.setViewportSize({width: 390, height: 844});
  await page.goto("http://dashboard.test/#/sessions/active");
  await connect();
  const viewer = page.frameLocator("#desktop").getByText("Read-only live browser");
  await viewer.waitFor();
  const box = await page.locator("#desktop").boundingBox();
  assert.deepEqual([box.width, box.x], [390, 0]);
  await viewer.click();
  await page.locator("#status-toggle").click();
  assert.equal(await page.locator("#edit-session").isVisible(), false);
  assert.match(await page.locator("#stat-match").innerText(), /2023-11-/);
  await page.locator("#status-toggle").click();
  assert.equal(state.commands.length, 0);
  assert.equal(state.takeovers, 0);
  assert.equal(await page.getByRole("button", {name: "Take control"}).count(), 0);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await page.getByRole("button", {name: "Full size"}).click();
  assert.equal((await page.locator("#desktop").boundingBox()).width, 1280);
  assert.equal(await page.getByRole("button", {name: "Pan", exact: true}).count(), 0);
  const left = await page.locator('#stage [data-slot="scroll-area-viewport"]').evaluate(stage => stage.scrollLeft);
  await page.keyboard.press("ArrowRight");
  await t.waitFor(async () => assert.ok(await page.locator('#stage [data-slot="scroll-area-viewport"]').evaluate(
    (stage, previousLeft) => stage.scrollLeft > previousLeft, left,
  )));
  assert.equal(await frameReceivesInput(page), false);
  await page.getByRole("button", {name: "Fit"}).click();
  assert.equal((await page.locator("#desktop").boundingBox()).width, 390);
  assert.equal(await page.getByRole("button", {name: "Pan"}).count(), 0);
  await page.setViewportSize({width: 1280, height: 800});
  await page.getByRole("button", {name: "Fit"}).waitFor({state: "hidden"});
  await page.setViewportSize({width: 390, height: 844});
  await page.getByRole("link", {name: "All sessions"}).click();
  await page.getByRole("heading", {name: "Active account"}).waitFor();
  assert.equal(await page.getByRole("button", {name: "New session"}).count(), 0);
  await page.getByRole("link").filter({hasText: "Private account"}).click();
  await page.getByText("Non-operator viewers cannot view or control it.", {exact: false}).waitFor();
  assert.ok(!state.thumbnails.includes("protected"));
  assert.ok(!state.watchStarts.includes("protected"));
});

test("operator creates a profile, explicitly takes, reconnects, and releases control", async t => {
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
  await page.getByRole("button", {name: "Create session"}).click();
  await page.getByRole("heading", {name: "Example account"}).waitFor();
  assert.equal(sessions[0].refresh_seconds, 120);
  await page.locator("#details").getByText("No validated check", {exact: false}).waitFor();
  await page.locator("#control").click();
  const desktop = page.frameLocator('iframe[title="Selkies remote browser"]');
  await desktop.getByText("Remote browser").waitFor();
  assert.equal(state.desktopLoads, 1);
  await page.setViewportSize({width: 390, height: 844});
  await page.getByRole("button", {name: "Full size"}).click();
  await page.getByRole("button", {name: "Pan", exact: true}).click();
  assert.equal(await frameReceivesInput(page), false);
  await page.getByRole("button", {name: "Interact", exact: true}).click();
  assert.equal(await frameReceivesInput(page), true);
  // The button is painted smaller than its touch target, so measure where a tap reaches it.
  assert.ok(await page.locator("#control").evaluate(button => {
    const box = button.getBoundingClientRect();
    return [-21, 21].every(offset =>
      button.contains(document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2 + offset)));
  }));
  await page.setViewportSize({width: 1280, height: 800});
  await page.getByRole("button", {name: "Reconnect"}).click();
  await t.waitFor(() => assert.equal(state.desktopLoads, 2));
  assert.equal(state.renewals, 1);
  assert.equal(state.takeovers, 1);
  state.blockedRelease = true;
  await page.getByRole("button", {name: "Release control"}).click();
  await page.getByText("The signed-in page is not ready.", {exact: false}).waitFor();
  assert.ok(state.lease);
  await desktop.getByText("Remote browser").waitFor();
  assert.equal(state.desktopLoads, 3);
  state.blockedRelease = false;
  await page.getByRole("button", {name: "Release control"}).click();
  await page.getByText("Watching").waitFor();
  assert.equal(state.lease, null);
  await page.locator("#control").click();
  await page.getByRole("button", {name: "Release control"}).waitFor();
  await page.getByRole("link", {name: "All sessions"}).click();
  await t.waitFor(() => assert.equal(state.lease, null));
});

test("recovers previews after a service interruption and disconnects a revoked account", async t => {
  const {page, connect, sessions, state} = await fixture(t, {initial: profiles});
  await connect();
  const activePreview = page.getByRole("link").filter({hasText: "Active account"}).locator("img");
  await activePreview.waitFor();
  state.badList = true;
  await page.getByText("Couldn’t refresh sessions").waitFor();
  assert.equal(await page.getByTestId("SessionCard").count(), profiles.length);
  assert.equal(await page.getByText("Loading sessions…").count(), 0);
  assert.equal(await page.getByTestId("SessionCard").locator("img").count(), 0);
  state.badList = false;
  await activePreview.waitFor();
  assert.equal(await page.getByText("Couldn’t refresh sessions").count(), 0);
  state.revoked = true;
  await page.getByRole("heading", {name: "Connect"}).waitFor();
  assert.equal(await page.getByTestId("SessionCard").count(), 0);
});

test("renews control and watch streams without reloading and shows explicit expired-control state", async t => {
  const {page, connect, sessions, state} = await fixture(t, {initial: profiles});
  await page.clock.install();
  await connect();
  await page.getByRole("link").filter({hasText: "Private account"}).click();
  await page.frameLocator("#desktop").getByText("Read-only live browser").waitFor();
  await page.clock.fastForward(20500);
  await t.waitFor(() => assert.ok(state.watchStarts.length >= 2));
  assert.equal(state.watchLoads, 1);
  await page.getByRole("button", {name: "Reconnect"}).click();
  await t.waitFor(() => assert.equal(state.watchLoads, 2));

  await page.locator("#control").click();
  await page.frameLocator("#desktop").getByText("Remote browser").waitFor();
  await page.clock.fastForward(20500);
  await t.waitFor(() => assert.equal(state.renewals, 1));
  assert.equal(state.desktopLoads, 1);
  state.lease = null;
  sessions[2].status = "needs_sign_in";
  await page.clock.fastForward(20000);
  await page.getByRole("heading", {name: "Private control expired"}).waitFor();
  assert.equal(await page.locator("#desktop").count(), 0);
  await page.getByRole("button", {name: "Watch live"}).click();
  await page.frameLocator("#desktop").getByText("Read-only live browser").waitFor();
});

test("reload restores the filter and watch view until explicit disconnect from detail toolbar", async t => {
  const {page, connect, sessions, state} = await fixture(t, {initial: profiles});
  await connect();
  const filter = page.getByRole("searchbox");
  const active = page.getByRole("link").filter({hasText: "Active account"});
  await filter.fill("Active");
  await page.reload();
  await active.waitFor();
  assert.equal(await filter.inputValue(), "Active");
  assert.equal(await page.getByTestId("SessionCard").count(), 1);
  await active.click();
  await page.frameLocator("#desktop").getByText("Read-only live browser").waitFor();
  assert.equal(state.takeovers, 0);
  await page.reload();
  await page.frameLocator("#desktop").getByText("Read-only live browser").waitFor();
  assert.equal(state.takeovers, 0);
  assert.equal(await page.locator("h1:visible").textContent(), "Active account");
  await page.locator("#detail-sign-out").click();
  await page.reload();
  await page.getByLabel("Browser sessions access token").waitFor();
});

test("reload reopens private control only while the same lease is valid and shows expired state when gone", async t => {
  const {page, connect, sessions, state} = await fixture(t, {initial: profiles});
  await connect();
  await page.getByRole("link").filter({hasText: "Private account"}).click();
  await page.locator("#control").click();
  const viewer = page.frameLocator("#desktop").getByText("Remote browser");
  await viewer.waitFor();
  const lease = state.lease;
  await page.reload();
  await viewer.waitFor();
  assert.equal(state.lease, lease);
  assert.equal(state.takeovers, 1);
  assert.equal(state.renewals, 1);
  assert.equal(state.desktopLoads, 2);
  await page.getByRole("button", {name: "Release control"}).waitFor();

  state.lease = null;
  sessions[2].status = "needs_sign_in";
  await page.reload();
  await page.getByRole("heading", {name: "Private control expired"}).waitFor();
  await page.getByText("Private control is no longer available.").first().waitFor();
  assert.equal(await page.locator("#desktop").count(), 0);
  assert.equal(state.takeovers, 1);
  assert.equal(state.desktopLoads, 2);
});

test("transient startup failure preserves the connection and revocation clears it", async t => {
  const {page, connect, sessions, state} = await fixture(t, {initial: profiles});
  await connect();
  const active = page.getByRole("link").filter({hasText: "Active account"});
  await active.waitFor();
  state.badAuth = true;
  await page.reload();
  await page.getByText("Try again later").waitFor();
  state.badAuth = false;
  await page.reload();
  await active.waitFor();
  state.revoked = true;
  await page.reload();
  await page.getByText("Invalid access token.").waitFor();
  state.revoked = false;
  await page.reload();
  await page.getByLabel("Browser sessions access token").waitFor();
  assert.equal(await active.count(), 0);
});

test("private sign-in shows progress through slow opens, keeps a 502 inline and retries once", async t => {
  const first = Promise.withResolvers();
  const retry = Promise.withResolvers();
  const {page, state} = await fixture(t, {
    signIn: "protected", initial: [profiles[2]], clock: true,
    async onTakeover(route, count) {
      if (count === 1) {
        await first.promise;
        await route.fulfill({status: 502, contentType: "text/html", body: "Bad Gateway"});
        return true;
      }
      await retry.promise;
    },
  });
  await t.waitFor(() => assert.equal(state.takeovers, 1));
  assert.equal(await page.locator("#mode").textContent(), "Opening");
  assert.equal(await page.getByRole("button", {name: "Open sign-in"}).count(), 0);
  await page.clock.fastForward(5500);
  await page.getByText("Still waiting for the browser service.").waitFor();
  assert.equal(await page.locator("#stage-actions button").count(), 0);
  first.resolve();
  const again = page.getByRole("button", {name: "Try again"});
  await again.focus();
  const poll = page.waitForResponse(r => r.url().endsWith("/sessions/protected"));
  await page.clock.fastForward(1500);
  await poll;
  assert.ok(await again.evaluate(button => button === document.activeElement));
  assert.match(await page.locator("#stage-message").textContent(), /502/);
  assert.equal(await page.locator("#notice").isVisible(), false);
  await again.click();
  await t.waitFor(() => assert.equal(state.takeovers, 2));
  assert.equal(await again.count(), 0);
  assert.equal(await page.locator("#stage-title").textContent(), "Opening private browser…");
  await page.clock.fastForward(2000);
  assert.equal(await page.locator("#mode").textContent(), "Opening");
  retry.resolve();
  await page.getByRole("button", {name: "Done signing in"}).waitFor();
  assert.equal(state.takeovers, 2);
});

test("private sign-in times out and relinquishes a late grant without opening the viewer", async t => {
  const delayed = Promise.withResolvers();
  const {page, state} = await fixture(t, {
    signIn: "protected", initial: [profiles[2]], clock: true,
    onTakeover: () => delayed.promise,
  });
  await t.waitFor(() => assert.equal(state.takeovers, 1));
  await page.clock.fastForward(31000);
  assert.equal(await page.locator("#stage-title").textContent(), "Opening timed out");
  await page.getByRole("button", {name: "Try again"}).waitFor();
  const abandoned = page.waitForResponse(r => r.url().endsWith("/abandon"));
  delayed.resolve();
  assert.equal((await abandoned).status(), 200);
  assert.equal(state.lease, null);
  assert.equal(state.desktopLoads, 0);
});

test("center Open sign-in immediately replaces the action and handles a failed connection", async t => {
  const opening = Promise.withResolvers();
  const {page, state, sessions} = await fixture(t, {
    signIn: "protected", initial: [profiles[2]],
    async onTakeover(route, count) {
      if (count === 1) return;
      await opening.promise;
      await route.abort();
      return true;
    },
  });
  await page.getByRole("button", {name: "Done signing in"}).waitFor();
  state.lease = null;
  sessions[0].status = "needs_sign_in";
  await page.reload();
  await page.locator("#stage-actions").getByRole("button", {name: "Open sign-in"}).click();
  await page.getByRole("heading", {name: "Opening private browser…"}).waitFor();
  assert.equal(await page.getByRole("button", {name: "Open sign-in"}).count(), 0);
  opening.resolve();
  await page.getByText("Check your connection and try again.").waitFor();
  assert.equal(state.takeovers, 2);
  sessions[0].status = "private";
  await page.getByText("Sign-in is open in another tab").waitFor({timeout: 3000});
  assert.equal(await page.getByRole("button", {name: "Try again"}).count(), 0);
});

test("private sign-in opens directly, survives reload, handles expired lease, and surfaces broker check status on handback", async t => {
  const {page, sessions, state} = await fixture(t, {
    signIn: "protected",
    initial: [{...profiles[2], label: "Example account", url: "https://example.com/account"}],
  });
  const desktop = page.frameLocator("#desktop");
  const done = page.getByRole("button", {name: "Done signing in"});
  await done.waitFor();
  await desktop.getByText("Remote browser").waitFor();
  assert.equal(await page.getByLabel("Browser sessions access token").isVisible(), false);
  assert.equal(await page.getByRole("link", {name: "All sessions"}).getAttribute("href"), "/");
  assert.equal(await page.locator("#detail-sign-out").isVisible(), false);
  await page.locator("#details").getByText("example.com", {exact: false}).waitFor();
  await page.reload();
  await done.waitFor();
  await desktop.getByText("Remote browser").waitFor();
  assert.equal(state.takeovers, 1);
  assert.equal(state.renewals, 1);
  assert.equal(state.watchStarts.length, 0);

  // Expire lease and reload: must show expired state, NOT auto-takeover!
  state.lease = null;
  sessions[0].status = "needs_sign_in";
  await page.reload();
  await page.getByRole("heading", {name: "Private control expired"}).waitFor();
  assert.equal(state.takeovers, 1);
  await page.locator("#control").click();
  await done.waitFor();
  assert.equal(state.takeovers, 2);

  // A delayed renewal can fail after the broker releases control, before handback returns.
  const renew = Promise.withResolvers();
  const release = Promise.withResolvers();
  const released = Promise.withResolvers();
  state.renewResponse = renew.promise;
  state.releaseResponse = () => {
    released.resolve();
    return release.promise;
  };
  const renewing = page.waitForRequest(request => request.url().endsWith("/renew"));
  await page.getByRole("button", {name: "Reconnect"}).click();
  await renewing;
  await done.click();
  await released.promise;
  const rejected = page.waitForResponse(response => response.url().endsWith("/renew"));
  renew.resolve();
  assert.equal((await rejected).status(), 409);
  release.resolve();
  await page.getByRole("heading", {name: "Control handed back · No validated check"}).waitFor();
  assert.equal(state.lease, null);
  await page.reload();
  await page.getByRole("heading", {name: "Control handed back · No validated check"}).waitFor();
  assert.equal(state.takeovers, 2);

  // Verify pending_verification and verified states are distinctly surfaced
  sessions[0].sign_in_state = "pending_verification";
  sessions[0].check_state = "active";
  sessions[0].refresh_seconds = 900;
  await page.reload();
  await page.getByRole("heading", {name: "Control handed back · Verification pending"}).waitFor();

  sessions[0].sign_in_state = "verified";
  sessions[0].last_check_result = "verified";
  await page.reload();
  await page.getByRole("heading", {name: "Sign-in verified"}).waitFor();

  sessions[0].status = "error";
  sessions[0].last_check_result = "failed";
  await page.reload();
  await page.getByRole("heading", {name: "Check failed"}).waitFor();

  sessions[0].status = "private";
  await page.reload();
  await page.getByRole("heading", {name: "Sign-in is open in another tab"}).waitFor();
});

test("shows locked and idle states clearly on detail view", async t => {
  const {page, connect, sessions} = await fixture(t, {initial: profiles});
  await connect();
  await page.getByRole("link").filter({hasText: "Idle account"}).click();
  await page.getByRole("heading", {name: "No active browser"}).waitFor();
  sessions[1].status = "private";
  sessions[1].controller = "Other operator";
  await page.getByRole("heading", {name: "Private control active"}).waitFor();
  assert.equal(await page.locator("#control").isVisible(), false);
});

test("gateway-authenticated dashboard opens without a token prompt, supports watch and control, and prompts reload on expiry", async t => {
  const {page, sessions, state} = await fixture(t, {initial: profiles, gateway: true});
  const active = page.getByRole("link").filter({hasText: "Active account"});
  await active.locator("img").waitFor();
  assert.equal(await page.getByLabel("Browser sessions access token").isVisible(), false);
  assert.equal(await page.locator("#sign-out").isVisible(), false);
  await active.click();
  await page.frameLocator("#desktop").getByText("Read-only live browser").waitFor();
  assert.ok(state.watchStarts.includes("active"));
  assert.equal(await page.locator("#detail-sign-out").isVisible(), false);
  await page.locator("#control").click();
  await page.frameLocator("#desktop").getByText("Remote browser").waitFor();
  await page.reload();
  await page.frameLocator("#desktop").getByText("Remote browser").waitFor();
  assert.equal(state.takeovers, 1);
  assert.equal(state.renewals, 1);
  await page.getByRole("button", {name: "Release control"}).click();
  await page.getByText("Watching").waitFor();
  await page.getByRole("link", {name: "All sessions"}).click();
  const idleCard = page.getByRole("link").filter({hasText: "Idle account"});
  await idleCard.waitFor();
  await t.waitFor(() => assert.ok(state.thumbnails.includes("idle")), {timeout: 3000});
  const refreshed = page.waitForRequest(request => request.url().includes("/sessions/idle/thumbnail"));
  sessions[1].last_checked = 1700000900;
  await refreshed;
  state.revoked = true;
  await page.reload();
  await page.getByText("Reload this page to reconnect through your identity provider.").waitFor();
  assert.equal(await page.getByLabel("Browser sessions access token").isVisible(), false);
});


test("reads global and per-session activity with filtering, paging and recovery", async t => {
  const {page, state} = await fixture(t, {
    initial: [{id: "orders", label: "Orders", url: "https://example.org", status: "idle"}],
    timezoneId: "America/Los_Angeles",
  });
  await page.getByLabel("Browser sessions access token").fill("fixture-token");
  await page.getByRole("button", {name: "Connect", exact: true}).click();
  await page.getByRole("link", {name: /Orders/}).waitFor();
  await page.getByRole("link", {name: "Activity"}).click();
  const activity = page.locator("#activity");
  await activity.getByRole("heading", {name: "Activity"}).waitFor();
  await activity.getByText("No activity recorded.").waitFor();
  assert.equal(new URL(page.url()).hash, "#/activity");
  assert.equal(await page.title(), "Activity · Browser sessions");
  assert.equal(await page.locator("#overview").isVisible(), false);
  assert.equal(await activity.getByText("All sessions").isVisible(), true);
  state.auditPage = {
    events: [
      {timestamp: 1780000000, last_timestamp: 1780000020, count: 4, actor: "operator", actor_role: "operator",
        session_id: "orders", source: "gateway", summary: "Read session status", outcome: "succeeded", status: 200},
      {timestamp: 1780000010, count: 1, actor: "reporter", actor_role: "agent", session_id: "orders",
        source: "bearer", summary: "Browser action", detail: "Fill field", outcome: "denied", status: 403,
        reason: "This grant permits observation only."},
      {timestamp: 1780000010, count: 1, source: "viewer", summary: "Request browser frame", outcome: "succeeded", status: 204},
    ],
    next_before: 5,
  };
  await activity.getByRole("combobox", {name: "Show"}).click();
  await page.getByRole("option", {name: "Access history"}).click();
  await activity.getByText("Browser action · Fill field").waitFor();
  await activity.getByText("This grant permits observation only.").waitFor();
  await activity.getByText("4 requests · Last at 13:27:00").waitFor();
  const first = activity.locator("li time").first();
  assert.equal(await first.textContent(), "2026-05-28 13:26:40");
  assert.equal(await first.getAttribute("datetime"), "2026-05-28T20:26:40.000Z");
  assert.equal(await activity.getByText("2026-05-28 13:26:50").count(), 2);
  await activity.getByText("No frame").waitFor();
  await activity.getByText("Unidentified · Viewer credential").waitFor();
  assert.deepEqual(state.auditRequests.at(-1), {category: "access"});
  await activity.getByRole("button", {name: "Load older activity"}).click();
  await activity.getByText("Read session status").nth(1).waitFor();
  assert.deepEqual(state.auditRequests.at(-1), {category: "access", before: "5"});

  // Polling keeps the loaded page intact instead of reloading the feed.
  const requests = state.auditRequests.length;
  await page.waitForTimeout(1500);
  assert.equal(state.auditRequests.length, requests);
  assert.equal(await activity.getByText("Read session status").count(), 2);

  // The page survives reload and returns to the session list.
  await page.reload();
  await activity.getByText("Browser action · Fill field").waitFor();
  assert.deepEqual(state.auditRequests.at(-1), {});
  await activity.getByRole("link", {name: "Sessions"}).click();
  await page.getByRole("link", {name: /Orders/}).waitFor();
  assert.equal(await activity.isVisible(), false);

  await page.getByRole("link", {name: /Orders/}).click();
  state.auditError = 503;
  await page.locator("#session-activity").click();
  await activity.getByText("Audit unavailable").waitFor();
  assert.equal(new URL(page.url()).hash, "#/sessions/orders/activity");
  assert.equal(await page.title(), "Orders activity · Browser sessions");
  assert.equal(await activity.getByText("Orders · orders").isVisible(), true);
  assert.equal(await page.locator("#detail").isVisible(), false);
  assert.deepEqual(state.auditRequests.at(-1), {session_id: "orders"});
  state.auditError = 0;
  await activity.getByRole("button", {name: "Refresh"}).click();
  await activity.getByText("Browser action · Fill field").waitFor();
  await activity.getByRole("link", {name: "Orders"}).click();
  await page.locator("#detail").waitFor();
  assert.equal(new URL(page.url()).hash, "#/sessions/orders");

  await page.goto("http://dashboard.test/#/sessions/missing/activity");
  await activity.getByText("missing · missing").waitFor();
  assert.deepEqual(state.auditRequests.at(-1), {session_id: "missing"});
  state.auditError = 401;
  await activity.getByRole("button", {name: "Refresh"}).click();
  await page.getByRole("button", {name: "Connect", exact: true}).waitFor();
  assert.equal(await activity.isVisible(), false);
});

test("mobile private handoff streams a phone viewport with 1-finger scroll, smart keyboard, select picker, tabs, fullscreen, and Desktop fallback", async t => {
  const {page, state} = await fixture(t, {
    signIn: "protected",
    initial: [{...profiles[2], label: "SpotHero", url: "https://spothero.com/checkout"}],
  });
  await page.setViewportSize({width: 412, height: 915});
  const wsEvents = [];
  let activeWs = null;
  let wsCount = 0;
  const sampleJpeg = await page.screenshot({type: "jpeg", quality: 60});
  await page.routeWebSocket("ws://dashboard.test/desktop/*/mobile", ws => {
    wsCount++;
    activeWs = ws;
    ws.send(JSON.stringify({
      type: "meta",
      width: 412,
      height: 680,
      url: "https://spothero.com/checkout/reservation-42",
      canBack: true,
      canForward: false,
      tabs: [{id: "tab-1", title: "SpotHero Checkout", url: "https://spothero.com/checkout/reservation-42", primary: true, active: true}],
    }));
    ws.onMessage(raw => {
      const msg = JSON.parse(String(raw));
      wsEvents.push(msg);
      if (msg.type === "resize") {
        ws.send(sampleJpeg);
      } else if (msg.type === "tap" && msg.y < 120) {
        ws.send(JSON.stringify({
          type: "focus", kind: "input", inputType: "email", inputMode: "email",
          autocomplete: "email", label: "Email", placeholder: "you@example.com",
          isPassword: false, isMultiline: false,
        }));
      } else if (msg.type === "tap" && msg.y >= 120 && msg.y < 220) {
        ws.send(JSON.stringify({
          type: "focus", kind: "iframe", label: "Card number",
        }));
      } else if (msg.type === "tap" && msg.y >= 220 && msg.y < 320) {
        ws.send(JSON.stringify({
          type: "focus", kind: "select", label: "Expiration Month", multiple: false,
          options: [
            {index: 0, value: "01", label: "01 - January", disabled: false, selected: true, group: "Q1"},
            {index: 1, value: "02", label: "02 - February", disabled: false, selected: false, group: "Q1"},
          ],
        }));
      } else if (msg.type === "tap" && msg.y >= 320 && msg.y < 420) {
        ws.send(JSON.stringify({
          type: "focus", kind: "select", label: "Extras", multiple: true,
          options: [
            {index: 0, value: "ev", label: "EV Charger", disabled: false, selected: false, group: null},
            {index: 1, value: "covered", label: "Covered", disabled: false, selected: true, group: null},
          ],
        }));
      } else if (msg.type === "tap") {
        ws.send(JSON.stringify({type: "focus", kind: "none"}));
      }
    });
  });

  await page.goto("http://dashboard.test/sign-in/protected");
  await page.getByRole("button", {name: "Done signing in"}).waitFor();
  await page.locator("#mobile-canvas").waitFor({state: "visible"});
  assert.equal(state.desktopLoads, 0, "mobile mode should not spawn desktop Selkies iframe");
  assert.equal(wsCount, 1);
  await t.waitFor(() => assert.ok(wsEvents.some(e => e.type === "resize")));
  await page.locator("#mobile-url").getByText("spothero.com/checkout/reservation-42").waitFor();
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await t.waitFor(async () => {
    const dims = await page.locator("#mobile-canvas").evaluate(c => [c.width, c.height]);
    assert.ok(dims[0] > 0 && dims[1] > 0);
  });

  // Tap email field -> input bar adapts type/placeholder and streams Gboard-style autocorrect diffs.
  const canvasBox = await page.locator("#mobile-canvas").boundingBox();
  await page.mouse.click(canvasBox.x + 120, canvasBox.y + 80);
  await t.waitFor(async () => assert.equal(await page.locator("#mobile-text-input").getAttribute("type"), "email"));
  assert.equal(await page.locator("#mobile-input-bar").getAttribute("data-focused"), "true");
  const input = page.locator("#mobile-text-input");
  await input.fill("teh");
  await t.waitFor(() => assert.ok(wsEvents.some(e => e.type === "text" && e.text === "teh")));
  await input.fill("the");
  await t.waitFor(() => {
    assert.ok(wsEvents.filter(e => e.type === "key" && e.key === "Backspace").length >= 2);
    assert.ok(wsEvents.some(e => e.type === "text" && e.text === "he"));
  });
  await page.getByRole("button", {name: "Backspace"}).click();
  await page.getByRole("button", {name: "Next field"}).click();
  await page.getByRole("button", {name: "Previous field"}).click();
  await t.waitFor(() => {
    assert.ok(wsEvents.some(e => e.type === "key" && e.key === "Tab" && e.shift === false));
    assert.ok(wsEvents.some(e => e.type === "key" && e.key === "Tab" && e.shift === true));
  });
  await input.press("Backspace");
  await page.getByRole("button", {name: "Send Enter"}).click();
  await t.waitFor(() => assert.ok(wsEvents.some(e => e.type === "key" && e.key === "Enter")));

  // Cross-origin iframe focus (e.g. Stripe card field) and focus clear.
  await page.mouse.click(canvasBox.x + 120, canvasBox.y + 160);
  await t.waitFor(async () => {
    assert.match(await input.getAttribute("placeholder"), /Card number/);
  });
  await page.mouse.click(canvasBox.x + 120, canvasBox.y + 480);
  await t.waitFor(async () => assert.equal(await page.locator("#mobile-input-bar").getAttribute("data-focused"), "false"));

  // Single-select picker with optgroup, then multi-select picker.
  await page.mouse.click(canvasBox.x + 120, canvasBox.y + 260);
  await page.getByRole("heading", {name: "Expiration Month"}).waitFor();
  await page.getByRole("option", {name: "02 - February"}).click();
  await t.waitFor(() => assert.ok(wsEvents.some(e => e.type === "select" && e.indices[0] === 1)));
  await page.getByRole("dialog", {name: "Expiration Month"}).waitFor({state: "hidden"});

  await page.mouse.click(canvasBox.x + 120, canvasBox.y + 360);
  await page.getByRole("heading", {name: "Extras"}).waitFor();
  await page.getByRole("option", {name: "EV Charger"}).click();
  await page.locator("#mobile-select-done").click();
  await t.waitFor(() => assert.ok(wsEvents.some(e => e.type === "select" && e.indices.includes(0) && e.indices.includes(1))));

  // Touch 1-finger scroll + touch tap + wheel scroll.
  await page.locator("#mobile-canvas").evaluate(el => {
    const rect = el.getBoundingClientRect();
    const makeTouch = (x, y) => new Touch({identifier: 1, target: el, clientX: rect.left + x, clientY: rect.top + y});
    el.dispatchEvent(new TouchEvent("touchstart", {touches: [makeTouch(150, 300)], changedTouches: [makeTouch(150, 300)], bubbles: true, cancelable: true}));
    el.dispatchEvent(new TouchEvent("touchmove", {touches: [makeTouch(150, 220)], changedTouches: [makeTouch(150, 220)], bubbles: true, cancelable: true}));
    el.dispatchEvent(new TouchEvent("touchend", {touches: [], changedTouches: [makeTouch(150, 220)], bubbles: true, cancelable: true}));
    el.dispatchEvent(new TouchEvent("touchstart", {touches: [makeTouch(100, 90)], changedTouches: [makeTouch(100, 90)], bubbles: true, cancelable: true}));
    el.dispatchEvent(new TouchEvent("touchend", {touches: [], changedTouches: [makeTouch(100, 90)], bubbles: true, cancelable: true}));
    el.dispatchEvent(new WheelEvent("wheel", {clientX: rect.left + 100, clientY: rect.top + 100, deltaY: 90, bubbles: true, cancelable: true}));
  });
  await t.waitFor(() => assert.ok(wsEvents.some(e => e.type === "scroll" && e.dy > 0)));

  // Navigation bar + multi-tab switcher + Open in device browser + Fullscreen + phone Back button.
  await page.getByRole("button", {name: "Enter full screen"}).click();
  await page.getByRole("button", {name: "Exit full screen"}).waitFor({state: "visible"});
  assert.equal(await page.locator("#mobile-bar").isVisible(), false);
  assert.equal(await page.locator("#mobile-input-bar").isVisible(), false);
  await page.getByRole("button", {name: "Toggle keyboard bar"}).click();
  assert.equal(await page.locator("#mobile-input-bar").isVisible(), true);
  // Phone Back button navigates remote browser back instead of leaving the session.
  const backCountBefore = wsEvents.filter(e => e.type === "nav" && e.action === "back").length;
  await page.evaluate(() => history.back());
  await t.waitFor(() => {
    assert.ok(wsEvents.filter(e => e.type === "nav" && e.action === "back").length > backCountBefore);
  });
  await page.getByRole("button", {name: "Exit full screen"}).click();
  await page.locator("#mobile-bar").waitFor({state: "visible"});

  await page.getByRole("button", {name: "Back", exact: true}).click();
  await page.getByRole("button", {name: "Reload page"}).click();
  await t.waitFor(() => {
    assert.ok(wsEvents.some(e => e.type === "nav" && e.action === "back"));
    assert.ok(wsEvents.some(e => e.type === "nav" && e.action === "reload"));
  });
  assert.equal(await page.getByRole("button", {name: "Open in device browser"}).count(), 0);

  activeWs.send(JSON.stringify({
    type: "meta",
    width: 412,
    height: 680,
    url: "https://accounts.google.com/signin",
    canBack: false,
    canForward: true,
    tabs: [
      {id: "tab-1", title: "SpotHero Checkout", url: "https://spothero.com/checkout/reservation-42", primary: true, active: false},
      {id: "tab-2", title: "Google Sign-In", url: "https://accounts.google.com/signin", primary: false, active: true},
    ],
  }));
  await page.getByRole("button", {name: "Forward", exact: true}).click();
  await t.waitFor(() => assert.ok(wsEvents.some(e => e.type === "nav" && e.action === "forward")));
  await page.locator("#mobile-tabs").getByText("2").waitFor();
  await page.locator("#mobile-tabs").click();
  await page.getByRole("heading", {name: "Open tabs"}).waitFor();
  await page.locator("#mobile-tab-close-sheet").click();
  await page.locator("#mobile-tabs").click();
  await page.getByRole("button", {name: "Close tab Google Sign-In"}).click();
  await page.getByRole("button", {name: /SpotHero Checkout/}).click();
  await t.waitFor(() => {
    assert.ok(wsEvents.some(e => e.type === "tab" && e.action === "close" && e.id === "tab-2"));
    assert.ok(wsEvents.some(e => e.type === "tab" && e.action === "switch" && e.id === "tab-1"));
  });

  // Error message and unexpected socket close surface cleanly; Reconnect restores stream.
  activeWs.send(JSON.stringify({type: "error", message: "Viewport busy"}));
  await page.getByText("Viewport busy").waitFor();
  await activeWs.close();
  await page.locator("#mobile-url").getByText("Disconnected", {exact: false}).waitFor();

  // Reconnect renews and reconnects mobile WS; Desktop toggle switches to Selkies and back.
  await menuAction(page, "Reconnect");
  await t.waitFor(() => assert.equal(wsCount, 2));
  await menuAction(page, "Desktop view");
  await page.frameLocator("#desktop").getByText("Remote browser").waitFor();
  assert.equal(state.desktopLoads, 1);
  assert.equal(await page.locator("#mobile-stage").isVisible(), false);
  await menuAction(page, "Phone view");
  await page.locator("#mobile-canvas").waitFor({state: "visible"});
  assert.equal(wsCount, 3);
  await page.getByRole("button", {name: "Done signing in"}).click();
  await page.getByRole("heading", {name: "Control handed back · No validated check"}).waitFor();
  assert.equal(await page.locator("#mobile-stage").isVisible(), false);
  const handbackHeader = await page.locator("#viewer-toolbar").boundingBox();
  assert.ok(handbackHeader.height <= 56, `expected single-row compact handback header, got ${handbackHeader.height}`);
  // Reopening control from a handed-back sign-in link works in one tap.
  await page.getByRole("button", {name: "Take control"}).click();
  await page.locator("#mobile-canvas").waitFor({state: "visible"});
  assert.equal(wsCount, 4);
  const activeHeader = await page.locator("#viewer-toolbar").boundingBox();
  const activeNav = await page.locator("#mobile-bar").boundingBox();
  assert.ok(activeHeader.height <= 56, `expected single-row compact mobile toolbar, got ${activeHeader.height}`);
  assert.ok(activeHeader.height + activeNav.height <= 104, `expected compact total mobile chrome, got ${activeHeader.height + activeNav.height}`);
});

test("operators pause, archive, restore and resume without losing the check or history", async t => {
  const profile = {...profiles[0], status: "idle", control_mode: "none", controller: null, check_state: "active"};
  const {page, sessions, state, connect} = await fixture(t, {initial: [profile]});
  await connect();
  await page.getByTestId("SessionCard").click();
  await page.frameLocator("#desktop").getByText("Read-only live browser").waitFor();
  await page.getByRole("button", {name: "Status"}).click();
  await page.getByText(/close the browser/).waitFor();
  const pause = page.getByRole("button", {name: "Pause", exact: true});
  state.changeConflict = true;
  await pause.click();
  await page.getByText("Session busy").waitFor();
  assert.ok(await page.locator("#desktop").isVisible());
  state.changeConflict = false;
  await pause.click();
  await page.getByRole("heading", {name: "Session paused"}).waitFor();
  assert.equal(await page.locator("#notice").isVisible(), false);
  assert.equal(await page.locator("#desktop").count(), 0);
  assert.equal(await page.locator("#control").isVisible(), false);
  assert.equal(await page.locator("#stat-checks").textContent(), "Paused");
  assert.match(await page.locator("#stat-last").textContent(), /Verified/);
  const requests = state.thumbnails.length;
  await page.getByRole("button", {name: "Archive"}).click();
  await page.getByRole("heading", {name: "Session archived"}).waitFor();
  await page.getByText(/stay paused when restored/).waitFor();
  assert.equal(await page.locator("#edit-session").isVisible(), false);
  await page.getByRole("link", {name: "All sessions"}).click();
  await page.getByText("All sessions are archived.").waitFor();
  assert.equal(await page.getByTestId("SessionCard").count(), 0);
  await page.getByRole("link", {name: "Archive (1)"}).click();
  await page.getByRole("heading", {name: "Archive", exact: true}).waitFor();
  await page.reload();
  await page.getByTestId("SessionCard").getByText("Archived", {exact: true}).waitFor();
  await page.getByTestId("SessionCard").click();
  await page.locator("#session-activity").click();
  await page.getByRole("combobox", {name: "Show"}).click();
  await page.getByRole("option", {name: "Sign-in history"}).click();
  await t.waitFor(() => assert.equal(state.auditRequests.at(-1)?.category, "sign_in"));
  assert.equal(state.auditRequests.at(-1).session_id, profile.id);
  await page.locator("#activity-back").click();
  await page.getByRole("button", {name: "Restore session"}).click();
  await page.getByRole("heading", {name: "Session paused"}).waitFor();
  await page.getByRole("link", {name: "All sessions"}).click();
  await page.getByTestId("SessionCard").getByText("Paused", {exact: true}).waitFor();
  assert.equal(await page.locator("#show-archive").isVisible(), false);
  assert.equal(state.thumbnails.length, requests);
  assert.equal(state.watchStarts.length, 1);
  await page.getByTestId("SessionCard").click();
  await page.getByRole("button", {name: "Resume session"}).click();
  await page.getByRole("heading", {name: "No active browser"}).waitFor();
  await page.locator("#status-toggle").click();
  assert.equal(await page.locator("#stat-checks").textContent(), "Active (every 15m)");
  assert.equal(sessions[0].ready_selector, profile.ready_selector);
  assert.deepEqual(state.changes.map(c => c.action), ["pause", "pause", "archive", "restore", "resume"]);
  assert.equal(state.takeovers, 0);
});

test("gateway management respects active control and restores an enabled session", async t => {
  const {page, state, sessions} = await fixture(t, {initial: profiles.slice(0, 2), gateway: true});
  await page.setViewportSize({width: 390, height: 780});
  await page.getByText("Active account").click();
  await page.locator("#status-toggle").click();
  await page.getByText("Release control before changing this session.").waitFor();
  for (const id of ["edit-session", "pause-session", "archive-session"]) {
    assert.ok(await page.locator("#" + id).isDisabled());
  }
  await page.getByRole("link", {name: "All sessions"}).click();
  await page.getByText("Idle account").click();
  await page.getByRole("heading", {name: "Idle account", level: 1}).waitFor();
  assert.ok(await page.locator("#status-toggle span").isVisible());
  const idleSummary = page.locator("#stage-meta");
  const idleControl = page.locator("#stage-actions").getByRole("button", {name: "Take control"});
  assert.ok(await idleSummary.isVisible());
  assert.ok(await idleControl.isVisible());
  await page.locator("#status-toggle").click();
  assert.equal(await idleSummary.isVisible(), false);
  assert.equal(await idleControl.isVisible(), false);
  assert.ok(await page.getByRole("button", {name: "Take control"}).isVisible());
  const name = await page.locator("#name").boundingBox();
  const actions = await page.locator("#viewer-actions").boundingBox();
  assert.ok(name.width >= 65 && name.x + name.width <= actions.x);
  await page.getByRole("button", {name: "Archive"}).click();
  await page.getByRole("heading", {name: "Session archived"}).waitFor();
  await page.getByRole("link", {name: "All sessions"}).click();
  await page.locator("#summary").getByText("1 session", {exact: true}).waitFor();
  await page.getByRole("searchbox").fill("Active");
  await page.locator("#show-archive").click();
  await page.getByTestId("SessionCard").filter({hasText: "Idle account"}).click();
  await page.locator("#status-toggle").click();
  await page.getByRole("button", {name: "Restore", exact: true}).click();
  await page.getByRole("heading", {name: "No active browser"}).waitFor();
  assert.equal(sessions[1].status, "idle");
  assert.deepEqual(state.changes, ["archive", "restore"].map(action => ({id: "idle", action, viaGateway: true})));
});

test("paused sessions stay closed in sign-in links and agent dashboards", async t => {
  const initial = [{...profiles[2], status: "paused", paused: true, browser_running: false}];
  for (const options of [{role: "agent"}, {signIn: "protected"}]) {
    const {page, state, connect} = await fixture(t, {initial, ...options});
    if (!options.signIn) {
      await connect();
      await page.getByTestId("SessionCard").click();
    }
    await page.getByRole("heading", {name: "Session paused"}).waitFor();
    await page.locator("#status-toggle").click();
    for (const id of ["session-actions", "control", "reactivate"]) {
      assert.equal(await page.locator("#" + id).isVisible(), false);
    }
    assert.equal(state.thumbnails.length + state.watchStarts.length + state.takeovers, 0);
  }
});

test("renaming a session preserves schedule changes made while the editor is open", async t => {
  const {page, connect, sessions} = await fixture(t, {initial: [profiles[1]]});
  await connect();
  await page.getByTestId("SessionCard").click();
  await page.locator("#status-toggle").click();
  const edit = page.getByRole("button", {name: "Edit session"});
  const modal = page.getByRole("dialog");
  await edit.click();
  await modal.getByLabel("Account name").fill("Renamed");
  Object.assign(sessions[0], {ready_selector: "#account", refresh_seconds: 900, check_url: "https://example.com/me"});
  await modal.getByText("Save changes").click();
  await modal.waitFor({state: "hidden"});
  assert.equal(sessions[0].label, "Renamed");
  assert.equal(sessions[0].refresh_seconds, 900);
  assert.equal(sessions[0].ready_selector, "#account");
  assert.equal(sessions[0].check_url, "https://example.com/me");
  await page.locator("#name").getByText("Renamed").waitFor();
  await edit.click();
  for (const field of ["Interval in seconds", "Signed-in element", "Check page"]) {
    await modal.getByLabel(field).fill("");
  }
  await modal.getByText("Save changes").click();
  await modal.waitFor({state: "hidden"});
  assert.equal(sessions[0].refresh_seconds, 0);
  assert.equal(sessions[0].ready_selector, "");
  assert.equal(sessions[0].check_url, null);
});

test("operators edit existing sessions and review sign-in observations", async t => {
  const {page, connect, state, sessions} = await fixture(t, {initial: [profiles[1]], timezoneId: "UTC"});
  await connect();
  await page.getByText("Idle account").first().click();
  await page.locator("#status-toggle").click();
  await page.getByRole("button", {name: "Edit session"}).click();
  const modal = page.getByRole("dialog");
  assert.equal(await modal.getByLabel("Session ID").isEditable(), false);
  await modal.getByLabel("Account name").fill("Orders");
  await modal.getByLabel("Interval in seconds").fill("300");
  await modal.getByLabel("Signed-in element").fill("#account");
  await modal.getByLabel("Check page").fill("https://example.com/orders");
  sessions[0].control_mode = "agent";
  await modal.getByText("Save changes").click();
  await modal.getByText("Session busy").waitFor();
  sessions[0].control_mode = "none";
  await modal.getByText("Save changes").click();
  await modal.waitFor({state: "hidden"});
  assert.equal(sessions[0].label, "Orders");
  assert.equal(sessions[0].refresh_seconds, 300);
  assert.equal(sessions[0].check_url, "https://example.com/orders");
  assert.equal(sessions[0].ready_selector, "#account");
  state.auditPage.events = [{
    timestamp: 1700000000, session_id: "idle", actor: "Broker", source: "scheduler",
    outcome: "needs_sign_in", summary: "Scheduled sign-in check", detail: "Signed-in element was missing",
  }];
  await page.locator("#session-activity").click();
  await page.getByRole("combobox", {name: "Show"}).click();
  await page.getByRole("option", {name: "Sign-in history"}).click();
  await page.getByText(/Signed-in element was missing/).waitFor();
  assert.equal(state.auditRequests.at(-1).category, "sign_in");
  assert.equal(state.auditRequests.at(-1).session_id, "idle");
  assert.match(await page.locator("#activity-events").innerText(), /2023-11-14 22:13:20/);
  assert.equal(await page.getByTestId("Activity--outcome").innerText(), "Sign-in required");
});

test("returning to the list restores its place, while activity opens at the top", async t => {
  const initial = Array.from({length: 12}, (_, index) => ({
    ...profiles[index % 3], id: "account-" + index, label: "Account " + String(index).padStart(2, "0"),
  }));
  for (const width of [1280, 390]) {
    const {page, connect} = await fixture(t, {initial});
    await page.setViewportSize({width, height: 700});
    await connect();
    await page.getByTestId("SessionCard").nth(11).waitFor();
    await page.waitForFunction(() => document.documentElement.scrollHeight - innerHeight >= 600);
    await page.evaluate(() => scrollTo(0, 600));
    await t.waitFor(async () => assert.equal(
      await page.evaluate(() => Object.values(JSON.parse(sessionStorage.getItem("browser-sessions.scroll")))[0]), 600));
    const settled = step => t.waitFor(async () => {
      const {top, limit} = await page.evaluate(() => ({
        top: scrollY, limit: document.documentElement.scrollHeight - innerHeight,
      }));
      assert.equal(top, 600, `${step} at ${width}px, maximum scroll ${limit}px`);
    }, {timeout: 5000});
    const open = page.getByTestId("SessionCard").filter({hasText: "Account 07"});
    await open.evaluate(card => card.click());
    await page.locator("#viewer-toolbar").waitFor();
    await page.goBack();
    await settled("Back from session");
    await open.evaluate(card => card.click());
    await page.getByRole("link", {name: "All sessions"}).click();
    await settled("All sessions");
    await page.reload();
    await settled("Reload");
    await page.locator("#open-activity").evaluate(link => link.click());
    await page.getByRole("heading", {name: "Activity"}).waitFor();
    assert.equal(await page.evaluate(() => scrollY), 0);
    await page.goBack();
    await settled("Back from activity");
  }
});

test("search reports matches and clears from the field, the keyboard and an empty result", async t => {
  const {page, connect} = await fixture(t, {initial: profiles});
  await connect();
  const search = page.getByRole("searchbox");
  const summary = page.locator("#summary");
  await summary.getByText("3 sessions", {exact: true}).waitFor();
  assert.equal(await page.getByRole("button", {name: "Clear search"}).count(), 0);
  await search.fill("idle");
  await summary.getByText("1 of 3 sessions", {exact: true}).waitFor();
  await page.getByRole("button", {name: "Clear search"}).click();
  await summary.getByText("3 sessions", {exact: true}).waitFor();
  assert.ok(await search.evaluate(input => input === document.activeElement));
  await search.fill("active");
  await search.press("Escape");
  assert.equal(await search.inputValue(), "");
  await search.fill("missing");
  await summary.getByText("0 of 3 sessions", {exact: true}).waitFor();
  await page.getByRole("button", {name: "Show all sessions"}).click();
  await page.getByTestId("SessionCard").nth(2).waitFor();
});

test("theme follows the system until a choice is made and survives reload", async t => {
  const {page, connect} = await fixture(t, {initial: profiles});
  const scheme = expected => t.waitFor(async () => assert.equal(
    await page.evaluate(() => getComputedStyle(document.documentElement).colorScheme), expected));
  await page.emulateMedia({colorScheme: "light"});
  await connect();
  await page.getByTestId("SessionCard").first().waitFor();
  await scheme("light");
  await page.emulateMedia({colorScheme: "dark"});
  await scheme("dark");
  await page.getByRole("button", {name: "Theme"}).click();
  await page.getByRole("menuitemradio", {name: "Light"}).click();
  await scheme("light");
  await page.reload();
  await page.getByTestId("SessionCard").first().waitFor();
  await scheme("light");
  await page.getByRole("button", {name: "Theme"}).click();
  assert.equal(await page.getByRole("menuitemradio", {name: "Light"}).getAttribute("aria-checked"), "true");
  await page.getByRole("menuitemradio", {name: "System"}).click();
  await scheme("dark");
});

test("activity retries a failed load and offers a way out of an empty filter", async t => {
  const {page, connect, state} = await fixture(t, {initial: profiles});
  await connect();
  state.auditError = 503;
  await page.locator("#open-activity").click();
  await page.getByText("Audit unavailable").waitFor();
  state.auditError = 0;
  await page.getByRole("button", {name: "Try again"}).click();
  await page.getByText("No activity recorded.").waitFor();
  await page.locator("#activity-category").click();
  await page.getByRole("option", {name: "Access history"}).click();
  await page.getByText("No activity of this type.").waitFor();
  await page.getByRole("button", {name: "Show all activity"}).click();
  await page.getByText("No activity recorded.").waitFor();
  assert.equal(state.auditRequests.at(-1).category, undefined);
});

test("Back leaves a watched and controlled session in one step", async t => {
  const {page, connect} = await fixture(t, {initial: profiles});
  await connect();
  const history = () => page.evaluate(() => window.history.length);
  await page.getByTestId("SessionCard").filter({hasText: "Active account"}).click();
  const opened = await history();
  await page.frameLocator("#desktop").getByText("Read-only live browser").waitFor();
  await page.getByRole("button", {name: "Take control"}).click();
  await page.frameLocator("#desktop").getByText("Remote browser").waitFor();
  await page.getByRole("button", {name: "Reconnect"}).click();
  await page.getByRole("button", {name: "Release control"}).click();
  await page.frameLocator("#desktop").getByText("Read-only live browser").waitFor();
  assert.equal(await history(), opened);
  await page.goBack();
  await page.getByTestId("SessionCard").first().waitFor();
});

test("Back drives the remote page during phone control and leaves the session afterwards", async t => {
  const {page, connect} = await fixture(t, {initial: profiles});
  await page.setViewportSize({width: 390, height: 844});
  const sent = [];
  await page.routeWebSocket("ws://dashboard.test/desktop/*/mobile", ws => {
    ws.send(JSON.stringify({type: "meta", url: "https://example.com/account", canBack: true, canForward: false, tabs: []}));
    ws.onMessage(raw => sent.push(JSON.parse(String(raw))));
  });
  const backs = () => sent.filter(event => event.type === "nav" && event.action === "back").length;
  const markers = () => page.evaluate(() => Boolean(window.history.state?.mobileNav));
  await connect();
  await page.getByTestId("SessionCard").filter({hasText: "Active account"}).click();
  await page.getByRole("button", {name: "Take control"}).click();
  await page.locator("#mobile-url").getByText("example.com/account").waitFor();
  await t.waitFor(async () => assert.ok(await markers()));
  await menuAction(page, "Desktop view");
  await page.frameLocator("#desktop").getByText("Remote browser").waitFor();
  await menuAction(page, "Phone view");
  await page.locator("#mobile-url").getByText("example.com/account").waitFor();
  await page.evaluate(() => window.history.back());
  await t.waitFor(() => assert.equal(backs(), 1));
  assert.ok(await page.locator("#mobile-canvas").isVisible());
  await menuAction(page, "Reconnect");
  await t.waitFor(async () => assert.ok(await markers()));
  await page.getByRole("button", {name: "Release control"}).click();
  await page.locator("#mobile-canvas").waitFor({state: "detached"});
  await page.evaluate(() => window.history.back());
  await page.getByTestId("SessionCard").first().waitFor();
  assert.equal(backs(), 1);
});
