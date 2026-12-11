const $ = id => document.getElementById(id);
const names = {
  idle: "Idle", active: "Active", private: "Private control",
  needs_sign_in: "Needs sign-in", error: "Check failed",
};
const priorities = {needs_sign_in: 0, error: 1, active: 2, private: 3, idle: 4};
const signInId = location.pathname.match(/^\/sign-in\/([a-z0-9-]{1,64})$/)?.[1];
const tabKey = signInId ? "browser-sessions.sign-in." + signInId : "browser-sessions.dashboard";
let gatewayAuth = !!signInId;
let token = "";
let role = "";
let sessions = [];
let control = null;
let watch = null;
let expiredControl = null;
let revision = 0;
let updating = false;
let watchPending = false;
let listError = "";
let activitySession = null;
let activityBefore = null;
let activityRequest = 0;
let startSignIn = !!signInId;
let listTimer, renewalTimer, watchRenewalTimer;
const cardViews = new Map();
const frames = new Map();

const selected = () => signInId ?? location.hash.match(/^#\/sessions\/([a-zA-Z0-9_-]+)$/)?.[1];
// Activity pages: "#/activity" covers every visible session, "#/sessions/ID/activity" one profile.
const activityRoute = () => {
  const match = signInId ? null : location.hash.match(/^#\/(?:sessions\/([a-zA-Z0-9_-]+)\/)?activity$/);
  return match && {id: match[1] ?? null};
};
const base = id => "/api/sessions/" + encodeURIComponent(id);
const label = state => names[state] ?? "Unknown";
const masked = state => state === "private" || (state === "needs_sign_in" && role !== "operator");
const browserRunning = session => session?.browser_running ?? (session?.status !== "idle");
const canWatch = session => !!session && !masked(session.status) &&
  (browserRunning(session) || (session.status === "needs_sign_in" && role === "operator"));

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

const pad = part => String(part).padStart(2, "0");

// Every dashboard time uses the browser's local zone as 24-hour HH:mm, or HH:mm:ss in activity.
function clockText(timestamp, seconds = false) {
  const date = new Date(timestamp * 1000);
  return pad(date.getHours()) + ":" + pad(date.getMinutes()) + (seconds ? ":" + pad(date.getSeconds()) : "");
}

function dateText(timestamp, seconds = false) {
  if (!timestamp) return "";
  const date = new Date(timestamp * 1000);
  const day = String(date.getFullYear()).padStart(4, "0") + "-" + pad(date.getMonth() + 1) + "-" + pad(date.getDate());
  return day + " " + clockText(timestamp, seconds);
}

function setCardTimestamp(value, timestamp) {
  const time = value.querySelector("time");
  const missing = timestamp == null;
  time.hidden = missing;
  value.querySelector("span").hidden = !missing;
  if (missing) {
    time.removeAttribute("datetime");
    time.textContent = "";
    return;
  }
  time.dateTime = new Date(timestamp * 1000).toISOString();
  time.textContent = dateText(timestamp);
}

function formatInterval(seconds) {
  return seconds % 60 === 0 ? (seconds / 60) + "m" : seconds + "s";
}

function signInStateText(session) {
  if (!session) return "Unavailable";
  if (session.sign_in_state === "needs_sign_in" || session.status === "needs_sign_in") return "Sign-in required";
  if (session.sign_in_state === "verified") return "Verified";
  if (session.sign_in_state === "pending_verification") return "Verification pending";
  return "No validated check";
}

function checkStateText(session) {
  if (!session) return "Unavailable";
  if (session.check_state === "active") return "Active (every " + formatInterval(session.refresh_seconds) + ")";
  if (session.check_state === "paused_for_control") return "Paused (control active)";
  if (session.check_state === "paused_for_sign_in") return "Paused (sign-in required)";
  if (session.check_state === "paused") return "Paused";
  if (session.refresh_seconds > 0) return "Active (every " + formatInterval(session.refresh_seconds) + ")";
  return session.ready_selector ? "Paused" : "Unconfigured";
}

function lastCheckText(session) {
  if (!session) return "—";
  const resultNames = {
    verified: "Verified",
    unverified_selector: "Selector matched (unverified)",
    handoff_unverified: "Handed back (no validated check)",
    needs_sign_in: "Sign-in required",
    failed: "Check failed",
  };
  const result = resultNames[session.last_check_result] ??
    (session.last_synced ? "Synced" : session.last_checked ? "Checked" : "Not checked yet");
  return session.last_checked ? result + " · " + dateText(session.last_checked) : result;
}

function browserStateText(session) {
  if (!session) return "Unavailable";
  if (session.status === "private") return "Locked in private control" + (session.controller ? " (" + session.controller + ")" : "");
  if (session.status === "error") return "Check failed" + (browserRunning(session) ? " · Browser running" : "");
  if (session.status === "active") return "Active" + (session.controller ? " · " + session.controller : "");
  return browserRunning(session) ? "Browser running" : "Idle · No active browser";
}

function cardCheckHint(session) {
  if (session.check_state === "active" || (session.refresh_seconds > 0 && !session.check_state)) {
    return "Checks " + formatInterval(session.refresh_seconds);
  }
  if (session.check_state === "paused" || session.check_state === "paused_for_control" || session.check_state === "paused_for_sign_in") {
    return "Checks paused";
  }
  return "No login check";
}

function siteHost(session) {
  if (!session?.url) return "";
  try { return new URL(session.url).hostname; } catch { return ""; }
}

async function request(path, {method = "GET", body, lease, image = false, keepalive = false} = {}) {
  const headers = gatewayAuth ? {} : {Authorization: "Bearer " + token};
  if (lease) headers["X-Session-Lease"] = lease;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const response = await fetch(gatewayAuth ? "/sign-in" + path : path, {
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

const narrowViewer = matchMedia("(max-width: 42rem)");
let fitDesktop = true;
let panDesktop = false;

function sizeDesktop() {
  const stage = $("stage");
  const narrow = narrowViewer.matches && !$("desktop").hidden;
  const native = narrow && !fitDesktop;
  const pan = native && (!control || panDesktop);
  $("fit").hidden = !narrow;
  $("fit").textContent = fitDesktop ? "Full size" : "Fit";
  $("fit").title = fitDesktop ? "Show the desktop at full size" : "Fit the entire desktop in the viewport";
  $("pan").hidden = !native || !control;
  $("pan").textContent = panDesktop ? "Interact" : "Pan";
  $("pan").setAttribute("aria-pressed", String(pan));
  stage.classList.toggle("native", native);
  stage.classList.toggle("panning", pan);
  stage.tabIndex = pan ? 0 : -1;
}

function hideDesktop() {
  $("desktop").hidden = true;
  $("desktop").removeAttribute("src");
  panDesktop = false;
  sizeDesktop();
}

function loadDesktop(url, force = false) {
  const frame = $("desktop");
  if (!force && frame.getAttribute("src") === url && !frame.hidden) return;
  if (force) frame.removeAttribute("src");
  if (frame.hidden) fitDesktop = !signInId;
  frame.hidden = false;
  sizeDesktop();
  if (force) queueMicrotask(() => { if (!frame.hidden) frame.src = url; });
  else frame.src = url;
}

function stopWatch() {
  clearInterval(watchRenewalTimer);
  if (!watch) return;
  watch = null;
  if (!control) hideDesktop();
}

function revokeUI() {
  clearInterval(renewalTimer);
  stopWatch();
  if (control) {
    control = null;
    saveTab();
  }
  hideDesktop();
}

function abandon() {
  const lease = control;
  revokeUI();
  if (!lease) return Promise.resolve();
  return request(base(lease.id) + "/abandon", {method: "POST", body: {}, lease: lease.key, keepalive: true});
}

function setStatusPanel(open) {
  $("status-panel").hidden = !open;
  $("status-toggle").setAttribute("aria-expanded", String(open));
  $("detail").classList.toggle("show-status", open);
}

function signedOut({forget = true} = {}) {
  revision++;
  stopPolling();
  revokeUI();
  expiredControl = null;
  setStatusPanel(false);
  document.body.classList.remove("viewer-mode");
  for (const container of [...frames.keys()]) clearFrame(container);
  cardViews.clear();
  $("cards").replaceChildren();
  sessions = [];
  listError = "";
  role = "";
  token = "";
  $("filter").value = "";
  if (forget) saveTab();
  $("auth").hidden = gatewayAuth;
  $("sign-out").hidden = $("overview").hidden = $("detail").hidden = $("activity").hidden = true;
  $("credential").value = "";
  if (!gatewayAuth) $("credential").focus();
  closeActivity();
  if ($("create-dialog").open) $("create-dialog").close();
}

function showControl(lease) {
  const {id, key} = lease;
  stopWatch();
  expiredControl = null;
  control = lease;
  saveTab();
  clearInterval(renewalTimer);
  renewalTimer = setInterval(async () => {
    if (document.hidden || $("control").disabled) return;
    const stamp = revision;
    try { await request(base(id) + "/renew", {method: "POST", body: {}, lease: key}); }
    catch (error) {
      if (control !== lease || stamp !== revision) return;
      if ([403, 404, 409].includes(error.status)) {
        expiredControl = {id, reason: "Private control expired or ended. Take control again to continue."};
      }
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
  clearInterval(listTimer);
  clearInterval(watchRenewalTimer);
}

function startPolling() {
  clearInterval(listTimer);
  if (document.hidden || !role) return;
  listTimer = setInterval(update, 1000);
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
  view.card.querySelector(".card-check").textContent = cardCheckHint(session);
  view.card.querySelector("h2").textContent = session.label;
  view.card.querySelector("p").textContent = session.controller || session.id;
  setCardTimestamp(view.card.querySelector('[data-time="last_accessed"]'), session.last_accessed);
  setCardTimestamp(view.card.querySelector('[data-time="last_refreshed"]'), session.last_refreshed);
  const running = browserRunning(session);
  if (session.status !== view.state || session.last_checked !== view.checked || running !== view.running) {
    view.sampled = false;
    view.state = session.status;
    view.checked = session.last_checked;
    view.running = running;
  }
  if (masked(session.status)) clearFrame(view.preview);
  view.preview.querySelector("span").textContent = session.status === "private" ? "Locked in private control"
    : masked(session.status) ? "Sign-in required · Preview hidden"
    : session.status === "idle" ? "No active browser"
    : session.status === "error" ? "Check failed · Waiting for preview"
    : "Waiting for preview";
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

function updateStatusPanel(session) {
  $("stat-browser").textContent = browserStateText(session);
  $("stat-signin").textContent = signInStateText(session);
  $("stat-checks").textContent = checkStateText(session);
  $("stat-last").textContent = lastCheckText(session);
  $("stat-controller").textContent = session?.controller || "";
  $("stat-controller-row").hidden = !session?.controller;
  const host = siteHost(session);
  $("stat-site").textContent = host;
  $("stat-site-row").hidden = !host;
}

function renderStageEmpty({title = "", text = "", meta = "", actions = []} = {}) {
  const show = Boolean(title || text || meta || actions.length);
  $("stage-empty").hidden = !show;
  message("stage-title", title);
  message("stage-message", text);
  message("stage-meta", meta);
  const container = $("stage-actions");
  container.replaceChildren();
  for (const item of actions) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = item.primary ? "primary" : "tool";
    button.textContent = item.label;
    button.onclick = item.onClick;
    container.append(button);
  }
  container.hidden = !actions.length;
}

function setModePill(text, mode) {
  $("mode").textContent = text;
  $("mode").hidden = !text;
  $("mode").dataset.mode = mode;
}

function setControlButton(text, done = false) {
  $("control-label").textContent = text;
  $("control-ico").setAttribute("d", done
    ? "M3.5 8.5l3 3 6-6.5"
    : "M3 2.5l4.2 10.5 1.8-4 4-1.8L3 2.5z");
}

function detail(session) {
  const id = selected();
  $("session-activity").hidden = !session || !!signInId;
  $("session-activity").href = "#/sessions/" + encodeURIComponent(id) + "/activity";
  const title = session?.label ?? id;
  $("name").textContent = title;
  $("name").title = title;
  document.title = title + " · Browser sessions";
  updateStatusPanel(session);
  $("detail-sign-out").hidden = gatewayAuth;
  const own = !!control && control.id === session?.id;
  const expired = !own && !!expiredControl && expiredControl.id === id;
  if (signInId) {
    renderSignIn(session, own, expired);
    return;
  }
  const lockedOther = !own && session?.status === "private";
  const hiddenForRole = !session || masked(session.status);
  const streamingWatch = !own && !expired && !hiddenForRole && watch?.id === session?.id;
  if (own) {
    loadDesktop("/desktop/" + encodeURIComponent(session.id) + "/");
  } else if (expired || hiddenForRole || !canWatch(session)) {
    stopWatch();
    hideDesktop();
  } else if (!streamingWatch) {
    void ensureWatch(session);
  }
  $("details").textContent = own ? "" : session?.controller
    ? "Controller: " + session.controller : signInStateText(session);
  $("details").title = $("details").textContent;
  $("control").hidden = role !== "operator" || !session || lockedOther;
  setControlButton(own ? "Release control" : expired ? "Resume control" : "Take control", own);
  $("control").title = !own && session?.status === "active"
    ? "End the current agent lease and enter private control" : "";
  $("reconnect").hidden = !(own || streamingWatch);
  if (!session) {
    setModePill("Unavailable", "locked");
    renderStageEmpty({title: "Session unavailable", text: "This session could not be loaded."});
    return;
  }
  if (own) {
    setModePill("Private control", "private");
    renderStageEmpty();
    return;
  }
  if (expired) {
    setModePill("Control expired", "expired");
    const actions = [];
    if (role === "operator" && !lockedOther) {
      actions.push({label: "Take control", primary: true, onClick: () => $("control").click()});
    }
    if (canWatch(session)) {
      actions.push({label: "Watch live", onClick: () => {
        expiredControl = null;
        message("notice");
        detail(sessions.find(s => s.id === selected()));
      }});
    }
    renderStageEmpty({
      title: "Private control expired",
      text: expiredControl.reason,
      meta: [browserStateText(session), "Sign-in: " + signInStateText(session), "Checks: " + checkStateText(session)].join(" · "),
      actions,
    });
    return;
  }
  if (lockedOther) {
    setModePill("Locked", "locked");
    renderStageEmpty({
      title: "Private control active",
      text: "Another operator controls this browser. Live preview is hidden until control is released.",
      meta: [browserStateText(session), "Checks: " + checkStateText(session)].join(" · "),
    });
    return;
  }
  if (hiddenForRole) {
    setModePill("Sign-in required", "locked");
    renderStageEmpty({
      title: "Preview hidden",
      text: "This session requires operator sign-in. Non-operator viewers cannot view or control it.",
      meta: "Checks: " + checkStateText(session),
    });
    return;
  }
  setModePill("Watching", "watch");
  if (streamingWatch) {
    renderStageEmpty();
    return;
  }
  if (!canWatch(session)) {
    renderStageEmpty({
      title: "No active browser",
      text: role === "operator"
        ? "This profile is idle. Take control to open the browser, or wait for an agent lease."
        : "This profile is idle with no active browser.",
      meta: ["Sign-in: " + signInStateText(session), "Checks: " + checkStateText(session), "Last check: " + lastCheckText(session)].join(" · "),
      actions: role === "operator" ? [{label: "Take control", primary: true, onClick: () => $("control").click()}] : [],
    });
    return;
  }
  renderStageEmpty({text: "Connecting live viewer…"});
}

function renderSignIn(session, own, expired) {
  const pending = session?.status === "needs_sign_in";
  const host = siteHost(session);
  $("details").textContent = host || "";
  $("details").title = host || "";
  $("control").hidden = !own && !pending;
  setControlButton(own ? "Done signing in" : "Open sign-in", own);
  $("reconnect").hidden = !own;
  if (own) {
    loadDesktop("/desktop/" + encodeURIComponent(session.id) + "/");
    setModePill("Private sign-in", "private");
    renderStageEmpty();
    return;
  }
  hideDesktop();
  if (!session) {
    setModePill("Unavailable", "locked");
    renderStageEmpty({title: "Session unavailable", text: "This sign-in session could not be loaded."});
    return;
  }
  if (expired) {
    setModePill("Control expired", "expired");
    renderStageEmpty({
      title: "Private control expired",
      text: expiredControl.reason,
      meta: [signInStateText(session), "Checks: " + checkStateText(session)].join(" · "),
      actions: pending ? [{label: "Open sign-in", primary: true, onClick: () => $("control").click()}] : [],
    });
    return;
  }
  if (pending) {
    setModePill("Sign-in required", "private");
    renderStageEmpty({
      title: "Sign-in required",
      text: startSignIn ? "Opening private browser…" : "Open the private browser to complete sign-in.",
      meta: [host, "Checks: " + checkStateText(session)].filter(Boolean).join(" · "),
      actions: startSignIn ? [] : [{label: "Open sign-in", primary: true, onClick: () => $("control").click()}],
    });
    if (startSignIn && document.visibilityState === "visible" && !document.prerendering) {
      startSignIn = false;
      queueMicrotask(() => $("control").click());
    }
    return;
  }
  if (session.status === "private") {
    setModePill("Locked", "locked");
    renderStageEmpty({
      title: "Sign-in is open in another tab",
      text: "Only the active operator tab can see or control the private browser.",
    });
    return;
  }
  if (session.status === "error") {
    setModePill("Check failed", "expired");
    renderStageEmpty({
      title: "Check failed",
      text: "The browser hit an error. Tell the agent and close this tab.",
      meta: "Last check: " + lastCheckText(session),
    });
    return;
  }
  setModePill("Handed back", "handoff");
  const verified = session.sign_in_state === "verified";
  const pendingVerify = session.sign_in_state === "pending_verification";
  renderStageEmpty({
    title: verified ? "Sign-in verified"
      : pendingVerify ? "Control handed back · Verification pending"
      : "Control handed back · No validated check",
    text: "The agent can resume. You can close this tab.",
  });
}

async function ensureWatch(session, force = false) {
  const id = session.id;
  if (watchPending || document.hidden || control?.id === id || expiredControl?.id === id) return;
  const stamp = revision;
  const ticketUrl = "/watch/" + encodeURIComponent(id) + "/ticket";
  watchPending = true;
  try {
    const result = await request(ticketUrl, {method: "POST", body: {}});
    if (stamp !== revision || selected() !== id || !role || control?.id === id) return;
    if (!result) {
      stopWatch();
      hideDesktop();
      detail(sessions.find(s => s.id === id));
      return;
    }
    const url = result.url || ("/watch/" + encodeURIComponent(id) + "/");
    watch = {id, url, expiresAt: result.expires_at};
    loadDesktop(url, force);
    clearInterval(watchRenewalTimer);
    watchRenewalTimer = setInterval(async () => {
      if (document.hidden || !watch || watch.id !== id || control?.id === id) return;
      try {
        const renewed = await request(ticketUrl, {method: "POST", body: {}});
        if (watch?.id !== id) return;
        if (renewed) {
          watch.expiresAt = renewed.expires_at;
        } else {
          stopWatch();
          detail(sessions.find(s => s.id === id));
        }
      } catch (error) {
        if (watch?.id !== id) return;
        stopWatch();
        if (error.status === 401) report(error);
        else void update();
      }
    }, 20000);
    detail(sessions.find(s => s.id === id));
  } catch (error) {
    if (stamp !== revision) return;
    stopWatch();
    if (error.status === 401) report(error);
    else if (error.status === 423) void update();
    else renderStageEmpty({title: "Viewer unavailable", text: error.message});
  } finally { watchPending = false; }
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
    if (activityRoute()) activityScope();
    else if (selected()) detail(sessions.find(s => s.id === selected()));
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
  closeActivity();
  for (const container of [...frames.keys()]) clearFrame(container);
  for (const view of cardViews.values()) view.sampled = false;
  stopWatch();
  if (control && control.id !== selected()) void abandon().catch(report);
  if (expiredControl && expiredControl.id !== selected()) expiredControl = null;
  if (!role) return;
  const activity = activityRoute();
  const inDetail = !activity && !!selected();
  document.body.classList.toggle("viewer-mode", inDetail);
  $("overview").hidden = inDetail || !!activity;
  $("detail").hidden = !inDetail;
  $("activity").hidden = !activity;
  if (!inDetail) setStatusPanel(false);
  document.title = "Browser sessions";
  if (activity) openActivity(activity.id);
  else if (inDetail) detail(sessions.find(s => s.id === selected()));
  else overview();
  startPolling();
  void update();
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
        startSignIn = false;
        expiredControl = {id: lease.id, reason: "Private control is no longer available."};
        notice = "Private control is no longer available.";
      }
    }
    role = who.role;
    $("filter").value = saved.filter ?? "";
    if (restore) showControl(lease);
    else saveTab();
    message("notice", notice);
    $("auth").hidden = true;
    $("sign-out").hidden = gatewayAuth;
    route();
  } catch (error) {
    if (gatewayAuth && !signInId && error.status === 404) {
      gatewayAuth = false;
      signedOut({forget: false});
      return;
    }
    signedOut({forget: !saved.token || error.status === 401});
    message("notice", gatewayAuth
      ? "Reload this page to reconnect through your identity provider."
      : error.message);
  }
}

function disconnect() {
  void abandon().catch(() => {});
  signedOut();
  message("notice");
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
$("sign-out").onclick = disconnect;
$("detail-sign-out").onclick = disconnect;
$("status-toggle").onclick = () => setStatusPanel($("status-panel").hidden);
narrowViewer.addEventListener("change", sizeDesktop);
$("fit").onclick = () => {
  fitDesktop = !fitDesktop;
  panDesktop = false;
  sizeDesktop();
  if (!fitDesktop && !signInId) {
    const stage = $("stage");
    stage.scrollLeft = (stage.scrollWidth - stage.clientWidth) / 2;
    if (!control) stage.focus({preventScroll: true});
  }
};
$("pan").onclick = () => {
  panDesktop = !panDesktop;
  sizeDesktop();
  if (panDesktop) $("stage").focus({preventScroll: true});
};
$("reconnect").onclick = async () => {
  const id = selected();
  if (!id || $("reconnect").disabled || $("control").disabled) return;
  const stamp = revision;
  const lease = control;
  $("reconnect").disabled = true;
  try {
    message("notice");
    if (lease?.id === id) {
      await request(base(id) + "/renew", {method: "POST", body: {}, lease: lease.key});
      if (stamp === revision && control === lease) {
        loadDesktop("/desktop/" + encodeURIComponent(id) + "/", true);
      }
    } else {
      const session = sessions.find(s => s.id === id);
      if (session && canWatch(session)) await ensureWatch(session, true);
    }
  } catch (error) {
    if (stamp !== revision || control !== lease) return;
    if (lease?.id === id && [403, 404, 409].includes(error.status)) {
      expiredControl = {id, reason: "Private control expired or ended. Take control again to continue."};
      revokeUI();
      void update();
    }
    report(error);
  } finally { $("reconnect").disabled = false; }
};
$("filter").oninput = () => {
  saveTab();
  overview();
};
window.addEventListener("hashchange", route);
document.addEventListener("visibilitychange", () => {
  startPolling();
  if (document.hidden) return;
  if (watch && Date.now() >= watch.expiresAt * 1000) stopWatch();
  void update();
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
  } catch (error) {
    if (control?.id === id && ![401, 403, 409].includes(error.status)) {
      loadDesktop("/desktop/" + encodeURIComponent(id) + "/", true);
    }
    if (control?.id === id && error.status === 423) {
      message("notice", "The signed-in page is not ready. Finish signing in and check the configured selector.");
      return;
    }
    if (control?.id === id && [403, 409].includes(error.status)) {
      expiredControl = {id, reason: "Private control expired or ended. Take control again to continue."};
      revokeUI();
      void update();
    }
    report(error);
  }
  finally { $("control").disabled = false; }
};

function closeActivity() {
  activityRequest++;
  $("activity-events").replaceChildren();
}

function activityScope() {
  const session = activitySession && sessions.find(s => s.id === activitySession);
  const name = session?.label ?? activitySession;
  $("activity-scope").textContent = activitySession ? name + " · " + activitySession : "All sessions";
  $("activity-back").href = activitySession ? "#/sessions/" + encodeURIComponent(activitySession) : "#/";
  $("activity-back-label").textContent = activitySession ? name : "Sessions";
  document.title = (activitySession ? name + " activity" : "Activity") + " · Browser sessions";
}

function openActivity(id) {
  activitySession = id;
  activityScope();
  $("activity-category").value = "";
  void loadActivity();
}

function activityRow(event) {
  const item = document.createElement("li");
  const time = document.createElement("time");
  time.dateTime = new Date(event.timestamp * 1000).toISOString();
  time.textContent = dateText(event.timestamp, true);
  const body = document.createElement("div");
  const title = document.createElement("strong");
  title.textContent = [event.summary, event.detail].filter(Boolean).join(" · ");
  const context = document.createElement("p");
  const sources = {gateway: "Dashboard sign-in", bearer: "API credential", viewer: "Viewer credential"};
  context.textContent = [
    event.actor || "Unidentified",
    event.actor_role === event.actor ? null : event.actor_role,
    event.session_id,
    sources[event.source],
  ].filter(Boolean).join(" · ");
  body.append(title, context);
  if (event.reason || event.count > 1) {
    const details = document.createElement("p");
    details.textContent = [
      event.reason === "X-Session-Lease required" ? "A control lease is required." : event.reason,
      event.count > 1 ? event.count + " requests · Last at " + clockText(event.last_timestamp, true) : "",
    ].filter(Boolean).join(" · ");
    body.append(details);
  }
  const outcome = document.createElement("span");
  outcome.className = "activity-outcome";
  outcome.dataset.outcome = event.outcome;
  outcome.textContent = ({succeeded: "Succeeded", denied: "Denied", failed: "Failed"})[event.outcome];
  if (event.status === 204) outcome.textContent = "No frame";
  item.append(time, body, outcome);
  return item;
}

async function loadActivity(older = false) {
  const stamp = ++activityRequest;
  const events = $("activity-events");
  const olderButton = $("older-activity");
  if (!older) {
    activityBefore = null;
    events.replaceChildren();
  }
  olderButton.disabled = true;
  olderButton.hidden = !activityBefore;
  message("activity-status", "Loading activity…");
  const filters = new URLSearchParams();
  if (activitySession) filters.set("session_id", activitySession);
  if ($("activity-category").value) filters.set("category", $("activity-category").value);
  if (older && activityBefore) filters.set("before", activityBefore);
  try {
    const result = await request("/api/audit?" + filters);
    if (stamp !== activityRequest) return;
    events.append(...result.events.map(activityRow));
    activityBefore = result.next_before;
    message("activity-status", events.childElementCount ? "" : "No activity recorded.");
  } catch (error) {
    if (stamp !== activityRequest) return;
    if (error.status === 401) report(error);
    else message("activity-status", error.message);
  } finally {
    if (stamp === activityRequest) {
      olderButton.disabled = false;
      olderButton.hidden = !activityBefore;
    }
  }
}

$("activity-category").onchange = $("refresh-activity").onclick = () => void loadActivity();
$("older-activity").onclick = () => void loadActivity(true);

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
  const back = document.querySelector(".back");
  back.href = "/";
  back.onclick = async event => {
    event.preventDefault();
    await abandon().catch(() => {});
    location.assign(back.href);
  };
  void connect("", saved);
}
else if (saved.token) void connect(saved.token, saved);
else {
  gatewayAuth = true;
  void connect("", saved);
}
