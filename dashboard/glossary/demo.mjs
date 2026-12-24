// Made-up sessions and a stand-in for the broker. `?demo=NAME` in a page address picks a scenario.
const now = Date.parse("2026-05-14T09:30:00Z") / 1000;
const minutes = 60;
const hours = 60 * minutes;

function session(id, label, values) {
  return {
    id,
    label,
    url: `https://${id}.example.com/account`,
    check_url: null,
    status: "idle",
    paused: false,
    controller: null,
    browser_running: false,
    control_mode: "none",
    sign_in_state: "verified",
    check_state: "active",
    ready_selector: "#account-menu",
    refresh_seconds: 900,
    last_check_result: "verified",
    last_checked: now - 6 * minutes,
    last_synced: now - 6 * minutes,
    last_accessed: now - 2 * hours,
    last_refreshed: now - 6 * minutes,
    ...values,
  };
}

const orders = session("orders", "Book orders", {
  status: "active",
  controller: "Price watcher",
  browser_running: true,
  control_mode: "agent",
  check_state: "paused_for_control",
  last_accessed: now - 1 * minutes,
});
const library = session("library", "Library loans", {});
const energy = session("energy", "Energy bills", {
  status: "needs_sign_in",
  sign_in_state: "needs_sign_in",
  last_check_result: "needs_sign_in",
});
const payroll = session("payroll", "Payroll", {
  status: "private",
  controller: "Operator",
  browser_running: true,
  control_mode: "private",
  check_state: "paused_for_control",
});
const travel = session("travel", "Travel bookings", { status: "error", last_check_result: "failed" });
const tickets = session("tickets", "Concert tickets", { status: "paused", paused: true, check_state: "paused" });
const news = session("newsletter", "Old newsletter", { status: "archived", check_state: "paused" });
const watched = { ...orders, controller: null, control_mode: "none", status: "idle", check_state: "active" };
const everything = [orders, library, energy, payroll, travel, tickets, news];

function event(minutesAgo, summary, values) {
  const timestamp = now - minutesAgo * minutes;
  return {
    timestamp,
    last_timestamp: timestamp,
    count: 1,
    actor: "Price watcher",
    actor_role: "agent",
    session_id: "orders",
    source: "bearer",
    summary,
    outcome: "succeeded",
    status: 200,
    ...values,
  };
}
const events = [
  event(1, "Read session status", { count: 12, last_timestamp: now - 20 }),
  event(3, "Acquire control"),
  event(6, "Check sign-in", {
    actor: "Scheduler",
    actor_role: "system",
    source: "scheduler",
    session_id: "energy",
    outcome: "needs_sign_in",
    reason: "The signed-in element is missing.",
  }),
  event(9, "Release control", {
    outcome: "denied",
    status: 409,
    reason: "X-Session-Lease required",
  }),
  event(21, "Check sign-in", {
    actor: "Scheduler",
    actor_role: "system",
    source: "scheduler",
    session_id: "library",
    outcome: "verified",
  }),
];

const pageMeta = {
  type: "meta",
  url: "https://orders.example.com/account",
  tabs: [{ id: "1", title: "Your orders", url: "https://orders.example.com/account", primary: true, active: true }],
  canBack: true,
  canForward: false,
};

// Every scenario starts from the full list seen by a signed-in operator.
const scenarios = {
  "": {},
  empty: { sessions: [] },
  loading: { list: "hold" },
  "list-error": { list: "fail" },
  stale: { list: "fail-later" },
  token: { isGateway: false },
  "signed-out": { identity: 503 },
  agent: { role: "agent" },
  connecting: { watch: "hold" },
  "no-viewer": { watch: "fail" },
  expired: { renew: 409 },
  "save-error": { save: 409 },
  opening: { takeover: "hold" },
  "opening-failed": { takeover: "fail" },
  elsewhere: { sessions: [{ ...energy, status: "private", control_mode: "private", browser_running: true }] },
  "no-activity": { events: [] },
  "activity-error": { audit: 503 },
  watched: { sessions: [watched] },
  field: { messages: [{ type: "focus", kind: "input", inputType: "email", label: "Email address" }] },
  options: {
    messages: [
      {
        type: "focus",
        kind: "select",
        label: "Delivery speed",
        multiple: false,
        options: [
          { index: 0, label: "Standard, 3 to 5 days", disabled: false, selected: true },
          { index: 1, label: "Next day", disabled: false, selected: false },
          { index: 2, label: "Collect in store", disabled: true, selected: false },
        ],
      },
    ],
  },
  tabs: {
    messages: [
      {
        ...pageMeta,
        tabs: [
          ...pageMeta.tabs,
          { id: "2", title: "Help centre", url: "https://help.example.com/", primary: false, active: false },
        ],
      },
    ],
  },
  dropped: { isDropped: true },
};

const style = `<style>
  body { margin: 0; font: 16px/1.5 system-ui, sans-serif; color: #1d2733; background: #f4f1ea }
  header { background: #24523f; color: white; padding: 18px 24px; font-size: 21px; font-weight: 650 }
  main { max-width: 860px; margin: auto; padding: 24px }
  h1 { font-size: 28px; margin: 0 0 16px }
  li { display: flex; justify-content: space-between; gap: 16px; background: white; padding: 16px 18px;
    margin-bottom: 12px; border-radius: 8px }
  ul { margin: 0; padding: 0 }
  span { color: #24523f; font-weight: 600 }
  p { max-width: 360px; height: 46px; border: 1px solid #9aa39d; border-radius: 6px; background: white;
    padding: 0 14px; line-height: 46px; margin: 0 0 14px }
  b { display: inline-block; background: #24523f; color: white; border-radius: 6px; padding: 11px 26px }
</style>`;
const rows = (items) => `<ul>${items.map(([name, state]) => `<li>${name} <span>${state}</span></li>`).join("")}</ul>`;
// The web page inside each session's browser.
const samples = {
  orders: `<header>Corner Bookshop</header><main><h1>Your orders</h1>${rows([
    ["A Field Guide to Clouds", "Arriving Friday"],
    ["Bread for Beginners", "Delivered"],
    ["The Night Train", "Delivered"],
    ["Knots and Splices", "Delivered"],
  ])}</main>`,
  library: `<header>Town Library</header><main><h1>Your loans</h1>${rows([
    ["Walks Along the River", "Due 21 May"],
    ["The Clockmaker", "Due 28 May"],
    ["Growing Tomatoes", "Reserved"],
  ])}</main>`,
  energy: `<header>Bright Energy</header><main><h1>Sign in</h1><p>Email address</p><p>Password</p><b>Continue</b></main>`,
};

const pictures = new Map();
/** The remote browser is a stream of pictures, so draw a sample page once for each size. */
function picture(browser, id, width, height, deviceScaleFactor = 1) {
  const key = [id, width, height, deviceScaleFactor].join();
  if (!pictures.has(key)) pictures.set(key, draw(browser, id, { viewport: { width, height }, deviceScaleFactor }));
  return pictures.get(key);
}
async function draw(browser, id, options) {
  const context = await browser.newContext(options);
  try {
    const page = await context.newPage();
    await page.setContent(style + samples[id]);
    return await page.screenshot();
  } finally {
    await context.close();
  }
}

const never = new Promise(() => {});

/** Answer every request of the dashboard in `page` with made-up data. */
export async function setup(page) {
  const browser = page.context().browser();
  const scenario = () => {
    const name = new URL(page.url()).searchParams.get("demo") ?? "";
    if (!scenarios[name]) throw new Error("Unknown demo scenario: " + name);
    return { role: "operator", isGateway: true, sessions: everything, events, ...scenarios[name] };
  };
  let lists = 0;
  let changes = {};
  await page.clock.setFixedTime(now * 1000);

  const answer = async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const demo = scenario();
    const json = (body, status = 200) => route.fulfill({ status, json: body });
    const fail = (status, error) => json({ error }, status);
    const follow = (behaviour) => (behaviour === "hold" ? never : fail(503, "The browser did not start."));
    if (url.pathname.startsWith("/sign-in/") && !demo.isGateway) return json({}, 404);
    const path = url.pathname.replace(/^\/sign-in/, "");
    if (path === "/api/whoami") {
      return demo.identity ? json({}, demo.identity) : json({ role: demo.role, name: "Operator" });
    }
    if (path === "/api/audit") {
      if (demo.audit) return fail(demo.audit, "The activity log is unavailable.");
      return json({ events: demo.events, next_before: demo.events.length ? 1 : null });
    }
    if (path === "/api/sessions" && request.method() === "GET") {
      lists++;
      if (demo.list === "hold") return never;
      if (demo.list === "fail" || (demo.list === "fail-later" && lists > 1)) return fail(503, "");
      return json(demo.sessions.map((row) => ({ ...row, ...changes[row.id] })));
    }
    if (path === "/api/sessions") return fail(409, "A session with this ID already exists.");
    const [, watchId] = path.match(/^\/watch\/([^/]+)\/ticket$/) ?? [];
    if (watchId) {
      if (demo.watch) return follow(demo.watch);
      return json({ url: `/watch/${watchId}/`, expires_at: now + 90 });
    }
    const [, id, action] = path.match(/^\/api\/sessions\/([^/]+)(?:\/(\w+))?$/) ?? [];
    const row = demo.sessions.find((candidate) => candidate.id === id);
    if (!row) return json({}, 404);
    if (action === "thumbnail") {
      if (id !== "orders" && id !== "library") return route.fulfill({ status: 204 });
      return route.fulfill({
        contentType: "image/png",
        headers: { "X-Frame-Captured-At": String(now - 2 * hours) },
        body: await picture(browser, id, 1280, 800),
      });
    }
    if (action === "takeover") {
      if (demo.takeover) return follow(demo.takeover);
      const held = { status: "private", controller: "Operator", control_mode: "private", browser_running: true };
      changes = { [id]: { ...held, check_state: "paused_for_control" } };
      return json({ lease_id: "demo", expires_at: now + 90, max_until: now + 1800 });
    }
    if (action === "renew" && demo.renew) {
      changes = {};
      return fail(demo.renew, "invalid, expired or superseded lease");
    }
    if (action === "release") {
      const idle = { status: "idle", controller: null, control_mode: "none", browser_running: true };
      changes = { [id]: { ...idle, check_state: "active", sign_in_state: "verified" } };
    }
    if (!action && request.method() === "PATCH") return fail(demo.save ?? 409, "The session is in use.");
    return json({ ...row, ...changes[id] });
  };
  await page.route(/\/(sign-in\/)?(api\/|watch\/[^/]+\/ticket)/, answer);

  // The viewer scales the remote desktop to its window.
  const frame = `<!doctype html><title>Remote browser</title><style>
    html, body { height: 100%; margin: 0; background: black }
    img { display: block; width: 100%; height: 100%; object-fit: contain }
  </style><img alt="" src="picture.png">`;
  await page.route(/\/(watch|desktop)\/[^/]+\/$/, (route) => route.fulfill({ contentType: "text/html", body: frame }));
  await page.route("**/picture.png", async (route) => {
    const id = new URL(route.request().url()).pathname.split("/").at(-2);
    await route.fulfill({ contentType: "image/png", body: await picture(browser, id, 1280, 800) });
  });
  await page.routeWebSocket(/\/desktop\/[^/]+\/mobile$/, (socket) => {
    const { messages = [], isDropped } = scenario();
    const id = new URL(socket.url()).pathname.split("/").at(-2);
    socket.onMessage(async (data) => {
      const message = JSON.parse(String(data));
      if (message.type !== "resize") return;
      socket.send(await picture(browser, id, message.width, message.height, message.dpr));
      for (const reply of [pageMeta, ...messages]) socket.send(JSON.stringify(reply));
      if (isDropped) await socket.close();
    });
  });
}
