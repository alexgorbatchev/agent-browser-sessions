const $ = id => document.getElementById(id);
const names = {
  idle: "Idle", active: "Active", private: "Private control",
  needs_sign_in: "Needs sign-in", error: "Check failed",
};
const priorities = {needs_sign_in: 0, error: 1, active: 2, private: 3, idle: 4};
const signInId = location.pathname.match(/^\/sign-in\/([a-z0-9-]{1,64})$/)?.[1];
const tabKey = signInId ? "browser-sessions.sign-in." + signInId : "browser-sessions.dashboard";
let token = "";
let role = "";
let sessions = [];
let control = null;
let revision = 0;
let updating = false;
let framePending = false;
let listError = "";
let startSignIn = !!signInId;
let frameTimer, listTimer, renewalTimer;
const cardViews = new Map();
const frames = new Map();

const selected = () => signInId ?? location.hash.match(/^#\/sessions\/([a-zA-Z0-9_-]+)$/)?.[1];
const base = id => "/api/sessions/" + encodeURIComponent(id);
const label = state => names[state] ?? "Unknown";
const masked = state => state === "private" || (state === "needs_sign_in" && role !== "operator");

function readTab() {
  try {
    return JSON.parse(sessionStorage.getItem(tabKey)) ?? {};
  } catch { return {}; }
}

function saveTab() {
  try {
    if (role) sessionStorage.setItem(tabKey, JSON.stringify({token, control, filter: $("filter").value}));
    else sessionStorage.removeItem(tabKey);
  } catch {
    // Live use still works when browser storage is unavailable.
  }
}

function message(id, text = "") {
  $(id).textContent = text;
  $(id).hidden = !text;
}

async function request(path, {method = "GET", body, lease, image = false, keepalive = false} = {}) {
  const headers = signInId ? {} : {Authorization: "Bearer " + token};
  if (lease) headers["X-Session-Lease"] = lease;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const response = await fetch(signInId ? "/sign-in" + path : path, {
    method, headers, body: body === undefined ? undefined : JSON.stringify(body),
    cache: "no-store", credentials: "same-origin", redirect: "error", keepalive,
  });
  if (response.status === 204 || (image && response.status === 423)) return null;
  if (!response.ok) {
    const data = await response.json().catch(() => ({}));
    const error = new Error(typeof data.error === "string" ? data.error : "Request failed (" + response.status + ").");
    error.status = response.status;
    throw error;
  }
  if (image) {
    return {blob: await response.blob(), captured: Number(response.headers.get("X-Frame-Captured-At"))};
  }
  return response.json();
}

function clearFrame(container) {
  const frame = frames.get(container);
  if (!frame) return;
  frame.img.remove();
  URL.revokeObjectURL(frame.url);
  frames.delete(container);
}

function displayFrame(container, snapshot, alt) {
  const frame = frames.get(container);
  const img = frame?.img ?? document.createElement("img");
  const url = URL.createObjectURL(snapshot.blob);
  img.alt = alt;
  img.draggable = false;
  img.src = url;
  if (frame) URL.revokeObjectURL(frame.url);
  else container.append(img);
  frames.set(container, {img, url, captured: snapshot.captured});
}

function revokeUI() {
  clearInterval(renewalTimer);
  if (control) {
    control = null;
    saveTab();
  }
  clearFrame($("stage"));
  $("desktop").hidden = true;
  $("desktop").removeAttribute("src");
}

function abandon() {
  const lease = control;
  revokeUI();
  if (!lease) return Promise.resolve();
  return request(base(lease.id) + "/abandon", {method: "POST", body: {}, lease: lease.key, keepalive: true});
}

function signedOut({forget = true} = {}) {
  revision++;
  stopPolling();
  revokeUI();
  for (const container of [...frames.keys()]) clearFrame(container);
  cardViews.clear();
  $("cards").replaceChildren();
  sessions = [];
  listError = "";
  role = "";
  token = "";
  $("filter").value = "";
  if (forget) saveTab();
  $("auth").hidden = !!signInId;
  $("sign-out").hidden = $("overview").hidden = $("detail").hidden = true;
  $("credential").value = "";
  if (!signInId) $("credential").focus();
  if ($("create-dialog").open) $("create-dialog").close();
}

function showControl(lease) {
  const {id, key} = lease;
  control = lease;
  saveTab();
  $("desktop").src = "/desktop/" + encodeURIComponent(id) + "/";
  renewalTimer = setInterval(async () => {
    if (document.hidden) return;
    try { await request(base(id) + "/renew", {method: "POST", body: {}, lease: key}); }
    catch (error) {
      if (control !== lease) return;
      revokeUI();
      report(error);
      void update();
    }
  }, 20000);
}

function report(error) {
  listError = "";
  if (error.status === 401) signedOut();
  message("notice", error.message);
}

function stopPolling() {
  clearInterval(frameTimer);
  clearInterval(listTimer);
}

function startPolling() {
  stopPolling();
  if (document.hidden || !role) return;
  listTimer = setInterval(update, 1000);
  if (selected()) frameTimer = setInterval(refreshDetailFrame, 300);
}

function dateText(timestamp) {
  return timestamp ? new Date(timestamp * 1000).toLocaleString() : "";
}

function renderCard(session) {
  let view = cardViews.get(session.id);
  if (!view) {
    const card = $("session-card").content.firstElementChild.cloneNode(true);
    card.href = "#/sessions/" + encodeURIComponent(session.id);
    view = {card, preview: card.querySelector(".preview"), pending: false, sampled: false};
    cardViews.set(session.id, view);
  }
  view.card.dataset.state = session.status;
  view.card.querySelector(".status").textContent = label(session.status);
  view.card.querySelector("h2").textContent = session.label;
  view.card.querySelector("p").textContent = session.controller || session.id;
  if (session.status !== view.state) {
    view.sampled = false;
    view.state = session.status;
  }
  if (masked(session.status)) clearFrame(view.preview);
  view.preview.querySelector("span").textContent = masked(session.status) ? "Preview hidden"
    : session.status === "idle" ? "No active browser" : "Waiting for preview";
  const capture = frames.get(view.preview)?.captured;
  const time = view.preview.querySelector("time");
  time.hidden = !(capture && session.status === "idle");
  time.textContent = time.hidden ? "" : "Captured " + dateText(capture);
  return view;
}

function overview() {
  const search = $("filter").value.trim().toLowerCase();
  const filtered = sessions.filter(s => (s.label + " " + s.id).toLowerCase().includes(search));
  filtered.sort((a,b) => (priorities[a.status] ?? 5) - (priorities[b.status] ?? 5) || a.label.localeCompare(b.label));
  $("summary").textContent = sessions.length === 1 ? "1 session" : sessions.length + " sessions";
  $("search-field").hidden = !sessions.length;
  $("new-session").hidden = role !== "operator";
  message("empty", !sessions.length ? "No sessions connected." : !filtered.length ? "No matching sessions." : "");
  const visible = new Set(filtered.map(s => s.id));
  for (const [id, view] of cardViews) {
    if (visible.has(id)) continue;
    clearFrame(view.preview);
    view.card.remove();
    cardViews.delete(id);
  }
  filtered.forEach((session, i) => {
    const view = renderCard(session);
    const sibling = $("cards").children[i];
    if (sibling !== view.card) $("cards").insertBefore(view.card, sibling ?? null);
    const rect = view.card.getBoundingClientRect();
    if (!masked(session.status) && rect.top < innerHeight && rect.bottom > 0 &&
        !view.pending && (session.status !== "idle" || !view.sampled)) {
      void thumbnail(session, view);
    }
  });
}

async function thumbnail(session, view) {
  view.pending = true;
  const stamp = revision;
  try {
    const blob = await request(base(session.id) + "/thumbnail", {image: true});
    if (stamp !== revision || cardViews.get(session.id) !== view || view.state !== session.status) return;
    if (blob) displayFrame(view.preview, blob, "");
    else clearFrame(view.preview);
    view.sampled = true;
  } catch (error) {
    clearFrame(view.preview);
    if (error.status === 401 && stamp === revision) report(error);
  } finally { view.pending = false; }
}

function detail(session) {
  $("name").textContent = session?.label ?? selected();
  document.title = $("name").textContent + " · Browser sessions";
  const own = control?.id === session?.id && !!control;
  if (signInId) {
    renderSignIn(session, own);
    return;
  }
  const protectedFrame = !session || masked(session.status);
  if (own || protectedFrame) clearFrame($("stage"));
  $("desktop").hidden = !own;
  $("details").textContent = session ? [!own && label(session.status), session.controller,
    session.last_checked && "Checked " + dateText(session.last_checked)].filter(Boolean).join(" · ") : "";
  $("control").hidden = role !== "operator" || !session || (!own && session.status === "private");
  $("control").textContent = own ? "Release control" : "Take control";
  $("control").title = !own && session?.status === "active" ? "End the current agent lease and enter private control" : "";
  $("mode").textContent = !session ? "" : own ? "Private control · Other viewers cannot watch."
    : "Watch only";
  const fallback = !session ? "Session unavailable." : protectedFrame ? "Preview hidden during sign-in or private control."
    : session.status === "idle" ? "No active browser." : "Waiting for the browser…";
  message("stage-message", own || frames.has($("stage")) ? "" : fallback);
}

function renderSignIn(session, own) {
  const pending = session?.status === "needs_sign_in";
  $("desktop").hidden = !own;
  const site = session?.url ? new URL(session.url).hostname : "";
  $("details").textContent = site;
  $("mode").textContent = own ? "Use the browser below to sign in." : "";
  $("control").hidden = !own && !pending;
  $("control").textContent = own ? "Done signing in" : "Open sign-in";
  const messageText = !session ? "Session unavailable." : pending ? "Opening private browser…"
    : session.status === "private" ? "Sign-in is open in another tab."
    : session.status === "error" ? "The browser hit an error. Tell the agent and close this tab."
    : "Sign-in handoff complete. You can close this tab.";
  message("stage-message", own ? "" : messageText);
  if (startSignIn && pending && document.visibilityState === "visible" && !document.prerendering) {
    startSignIn = false;
    queueMicrotask(() => $("control").click());
  }
}

async function refreshDetailFrame() {
  if (signInId) return;
  const id = selected();
  const session = sessions.find(s => s.id === id);
  if (!session || framePending || document.hidden || control?.id === id || masked(session.status)) return;
  const stamp = revision;
  framePending = true;
  try {
    const blob = await request(base(id) + "/watch", {image: true});
    if (stamp !== revision || selected() !== id || !role) return;
    const latest = sessions.find(s => s.id === id);
    if (!latest || control?.id === id || masked(latest.status)) return;
    if (blob) displayFrame($("stage"), blob, "Browser viewport");
    else clearFrame($("stage"));
    detail(latest);
  } catch (error) {
    if (stamp !== revision) return;
    clearFrame($("stage"));
    if (error.status === 401) report(error);
    else message("stage-message", "Browser preview unavailable.");
  } finally { framePending = false; }
}

async function update() {
  if (updating || !role) return;
  const stamp = revision;
  updating = true;
  try {
    const next = signInId ? [await request(base(signInId))] : await request("/api/sessions");
    if (stamp !== revision) return;
    if (listError && $("notice").textContent === listError) message("notice");
    listError = "";
    sessions = next;
    if (selected()) detail(sessions.find(s => s.id === selected()));
    else overview();
  } catch (error) {
    if (stamp === revision) {
      for (const container of [...frames.keys()]) clearFrame(container);
      for (const view of cardViews.values()) view.sampled = false;
      report(error);
      if (role) listError = error.message;
    }
  }
  finally { updating = false; }
}

function route() {
  revision++;
  for (const container of [...frames.keys()]) clearFrame(container);
  for (const view of cardViews.values()) view.sampled = false;
  if (control && control.id !== selected()) void abandon().catch(report);
  if (!role) return;
  $("overview").hidden = !!selected();
  $("detail").hidden = !selected();
  document.title = "Browser sessions";
  if (selected()) detail(sessions.find(s => s.id === selected()));
  else overview();
  startPolling();
  void update();
  void refreshDetailFrame();
}

async function connect(credential, saved = {}) {
  token = credential;
  try {
    const who = await request("/api/whoami");
    const lease = saved.control;
    let restore = false;
    let notice = "";
    if (who.role === "operator" && lease && lease.id === selected()) {
      try {
        await request(base(lease.id) + "/renew", {method: "POST", body: {}, lease: lease.key});
        restore = lease.id === selected();
      } catch (error) {
        if (![403, 404, 409].includes(error.status)) throw error;
        notice = "Private control is no longer available.";
      }
    }
    role = who.role;
    $("filter").value = saved.filter ?? "";
    if (restore) showControl(lease);
    else saveTab();
    message("notice", notice);
    $("auth").hidden = true;
    $("sign-out").hidden = !!signInId;
    route();
  } catch (error) {
    signedOut({forget: !saved.token || error.status === 401});
    message("notice", signInId ? "Reload this link to reconnect through PocketID." : error.message);
  }
}

$("connect").addEventListener("submit", async event => {
  event.preventDefault();
  const submit = event.currentTarget.querySelector("button");
  const credential = $("credential").value;
  $("credential").value = "";
  submit.disabled = true;
  try { await connect(credential); }
  finally { submit.disabled = false; }
});
$("sign-out").onclick = () => {
  void abandon().catch(() => {});
  signedOut();
  message("notice");
};
$("filter").oninput = () => {
  saveTab();
  overview();
};
window.addEventListener("hashchange", route);
document.addEventListener("visibilitychange", () => {
  startPolling();
  if (!document.hidden) void update();
});
// Unloading also happens on reload. Closed tabs stop renewing and expire server-side.
window.addEventListener("pageshow", event => {
  if (event.persisted) location.reload();
});

$("control").onclick = async () => {
  const id = selected();
  if (!id || $("control").disabled) return;
  startSignIn = false;
  $("control").disabled = true;
  const stamp = ++revision;
  try {
    message("notice");
    if (control?.id === id) {
      const lease = control;
      $("desktop").removeAttribute("src");
      await request(base(id) + "/release", {method: "POST", body: {}, lease: lease.key});
      if (control === lease) revokeUI();
    }
    else {
      const result = await request(base(id) + "/takeover", {method: "POST", body: {}});
      const lease = {id, key: result.lease_id};
      if (stamp !== revision || id !== selected()) {
        await request(base(id) + "/abandon", {method: "POST", body: {}, lease: lease.key});
        return;
      }
      showControl(lease);
    }
    await update();
    detail(sessions.find(s => s.id === selected()));
    void refreshDetailFrame();
  } catch (error) {
    if (control?.id === id && ![401, 403, 409].includes(error.status)) {
      $("desktop").src = "/desktop/" + encodeURIComponent(id) + "/";
    }
    if (control?.id === id && error.status === 423) {
      message("notice", "The signed-in page is not ready. Finish signing in and check the configured selector.");
      return;
    }
    if (control?.id === id && [403, 409].includes(error.status)) {
      revokeUI();
      void update();
    }
    report(error);
  }
  finally { $("control").disabled = false; }
};

$("new-session").onclick = () => {
  message("create-error");
  $("create-session").reset();
  $("create-dialog").showModal();
};
$("cancel-create").onclick = () => $("create-dialog").close();
$("create-session").onsubmit = async event => {
  event.preventDefault();
  const form = event.currentTarget;
  const submit = form.querySelector('[type="submit"]');
  submit.disabled = true;
  const fields = new FormData(form);
  const profile = {id: fields.get("id"), label: fields.get("label"), url: fields.get("url")};
  if (fields.get("interval")) profile.refresh_seconds = Number(fields.get("interval"));
  if (fields.get("selector")) profile.ready_selector = fields.get("selector");
  try {
    await request("/api/sessions", {method: "POST", body: profile});
    $("create-dialog").close();
    await update();
    location.hash = "/sessions/" + encodeURIComponent(profile.id);
  } catch (error) {
    if (error.status === 401) report(error);
    else message("create-error", error.message);
  } finally { submit.disabled = false; }
};

const saved = readTab();
if (signInId) {
  document.querySelector(".back").hidden = true;
  void connect("", saved);
}
else if (saved.token) void connect(saved.token, saved);
else signedOut();
