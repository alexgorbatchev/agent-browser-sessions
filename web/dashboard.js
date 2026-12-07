const $ = id => document.getElementById(id);
const names = {
  idle: "Idle", active: "Active", private: "Private control",
  needs_sign_in: "Needs sign-in", error: "Check failed",
};
const priorities = {needs_sign_in: 0, error: 1, active: 2, private: 3, idle: 4};
let token = "";
let role = "";
let sessions = [];
let control = null;
let revision = 0;
let updating = false;
let framePending = false;
let listError = "";
let frameTimer, listTimer, renewalTimer;
let actionQueue = Promise.resolve();
const cardViews = new Map();
const frames = new Map();

const selected = () => location.hash.match(/^#\/sessions\/([a-zA-Z0-9_-]+)$/)?.[1];
const base = id => "/api/sessions/" + encodeURIComponent(id);
const label = state => names[state] ?? "Unknown";
const masked = state => state === "private" || state === "needs_sign_in";

function message(id, text = "") {
  $(id).textContent = text;
  $(id).hidden = !text;
}

async function request(path, {method = "GET", body, lease, image = false, keepalive = false} = {}) {
  const headers = {Authorization: "Bearer " + token};
  if (lease) headers["X-Session-Lease"] = lease;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const response = await fetch(path, {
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
  control = null;
  actionQueue = Promise.resolve();
  clearFrame($("stage"));
  $("type-text").value = "";
  $("stage").classList.remove("control");
  $("stage").removeAttribute("tabindex");
  $("remote-input").hidden = true;
}

function abandon() {
  const lease = control;
  revokeUI();
  if (!lease) return Promise.resolve();
  return request(base(lease.id) + "/abandon", {method: "POST", body: {}, lease: lease.key, keepalive: true});
}

function signedOut() {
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
  $("auth").hidden = false;
  $("sign-out").hidden = $("overview").hidden = $("detail").hidden = true;
  $("credential").value = "";
  $("credential").focus();
  if ($("create-dialog").open) $("create-dialog").close();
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
  const protectedFrame = !session || (masked(session.status) && !own);
  if (protectedFrame) clearFrame($("stage"));
  $("details").textContent = session ? [!own && label(session.status), session.controller,
    session.last_checked && "Checked " + dateText(session.last_checked)].filter(Boolean).join(" · ") : "";
  $("control").hidden = role !== "operator" || !session || (!own && session.status === "private");
  $("control").textContent = own ? "Release control" : "Take control";
  $("control").title = !own && session?.status === "active" ? "End the current agent lease and enter private control" : "";
  $("remote-input").hidden = !own;
  $("stage").classList.toggle("control", own);
  if (own) $("stage").tabIndex = 0;
  else $("stage").removeAttribute("tabindex");
  $("mode").textContent = !session ? "" : own ? "Private control · Other viewers cannot watch."
    : "Watch only";
  const fallback = !session ? "Session unavailable." : protectedFrame ? "Preview hidden during sign-in or private control."
    : session.status === "idle" ? "No active browser." : "Waiting for the browser…";
  message("stage-message", frames.has($("stage")) ? "" : fallback);
}

async function refreshDetailFrame() {
  const id = selected();
  const session = sessions.find(s => s.id === id);
  if (!session || framePending || document.hidden || (masked(session.status) && control?.id !== id)) return;
  const stamp = revision;
  framePending = true;
  try {
    const blob = await request(base(id) + "/watch", {image: true, lease: control?.key});
    if (stamp !== revision || selected() !== id || !role) return;
    const latest = sessions.find(s => s.id === id);
    if (!latest || (masked(latest.status) && control?.id !== id)) return;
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
    const next = await request("/api/sessions");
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

function act(command) {
  const lease = control;
  if (!lease || lease.id !== selected()) return;
  actionQueue = actionQueue.then(() => sendAction(lease, command));
}

async function sendAction(lease, command) {
  if (control !== lease) return;
  try {
    await request(base(lease.id) + "/action", {method: "POST", body: command, lease: lease.key});
    if (control === lease) void refreshDetailFrame();
  } catch (error) {
    if (control !== lease) return;
    if ([403, 409, 423].includes(error.status)) revokeUI();
    report(error);
    void update();
  }
}

$("connect").addEventListener("submit", async event => {
  event.preventDefault();
  token = $("credential").value;
  $("credential").value = "";
  try {
    const who = await request("/api/whoami");
    role = who.role;
    message("notice");
    $("auth").hidden = true;
    $("sign-out").hidden = false;
    route();
  } catch (error) { signedOut(); report(error); }
});
$("sign-out").onclick = () => {
  void abandon().catch(() => {});
  signedOut();
  message("notice");
};
$("filter").oninput = overview;
window.addEventListener("hashchange", route);
document.addEventListener("visibilitychange", () => {
  startPolling();
  if (!document.hidden) void update();
});
window.addEventListener("pagehide", () => { void abandon().catch(() => {}); });

$("control").onclick = async () => {
  const id = selected();
  if (!id || $("control").disabled) return;
  $("control").disabled = true;
  const stamp = ++revision;
  try {
    message("notice");
    if (control?.id === id) {
      const lease = control;
      await actionQueue;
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
      control = lease;
      renewalTimer = setInterval(async () => {
        if (document.hidden) return;
        try { await request(base(id) + "/renew", {method: "POST", body: {}, lease: lease.key}); }
        catch (error) {
          if (control !== lease) return;
          revokeUI();
          report(error);
          void update();
        }
      }, 20000);
    }
    await update();
    detail(sessions.find(s => s.id === selected()));
    void refreshDetailFrame();
  } catch (error) {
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

// The picture may be letterboxed by the browser. Map only the displayed pixels.
$("stage").onclick = event => {
  const img = frames.get($("stage"))?.img;
  if (!img?.naturalWidth || !control) return;
  const box = img.getBoundingClientRect();
  const scale = Math.min(box.width / img.naturalWidth, box.height / img.naturalHeight);
  const x = (event.clientX - box.left - (box.width - img.naturalWidth * scale) / 2) / scale;
  const y = (event.clientY - box.top - (box.height - img.naturalHeight * scale) / 2) / scale;
  if (x < 0 || y < 0 || x >= img.naturalWidth || y >= img.naturalHeight) return;
  $("stage").focus();
  void act({action: "pointer", x: Math.floor(x), y: Math.floor(y)});
};
$("stage").addEventListener("wheel", event => {
  if (!control) return;
  event.preventDefault();
  void act({action: "scroll", x: Math.round(event.deltaX), y: Math.round(event.deltaY)});
}, {passive: false});
$("stage").onkeydown = event => {
  if (!control || event.ctrlKey || event.metaKey || event.altKey || event.isComposing || event.key === "Tab") return;
  const special = ["Enter", "Backspace", "Escape", "ArrowLeft", "ArrowUp", "ArrowRight", "ArrowDown"];
  if (event.key.length !== 1 && !special.includes(event.key)) return;
  event.preventDefault();
  void act(event.key.length === 1 ? {action: "text", text: event.key} : {action: "key", key: event.key});
};
$("remote-input").onsubmit = event => {
  event.preventDefault();
  const text = $("type-text").value;
  $("type-text").value = "";
  if (text) void act({action: "text", text});
};
for (const button of document.querySelectorAll("[data-key]")) {
  button.onclick = () => void act({action: "key", key: button.dataset.key});
}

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

signedOut();
