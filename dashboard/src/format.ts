import type { ISession, Status } from "./types";
export const names: Record<Status, string> = {
  idle: "Idle",
  active: "Active",
  private: "Private control",
  needs_sign_in: "Needs sign-in",
  error: "Check failed",
  paused: "Paused",
  archived: "Archived",
};
export const priorities: Record<Status, number> = {
  needs_sign_in: 0,
  error: 1,
  active: 2,
  private: 3,
  idle: 4,
  paused: 5,
  archived: 6,
};
export const stopped = (state: Status) => state === "paused" || state === "archived";
export const masked = (state: Status, role: string) =>
  stopped(state) || state === "private" || (state === "needs_sign_in" && role !== "operator");
export const browserRunning = (session: ISession) => session.browser_running ?? session.status !== "idle";
export const canWatch = (session: ISession | undefined, role: string) =>
  !!session &&
  !masked(session.status, role) &&
  (browserRunning(session) || (session.status === "needs_sign_in" && role === "operator"));

const pad = (part: number) => String(part).padStart(2, "0");

// Every dashboard time uses the browser's local zone as 24-hour HH:mm, or HH:mm:ss in activity.
export function clockText(timestamp: number, seconds = false) {
  const date = new Date(timestamp * 1000);
  return pad(date.getHours()) + ":" + pad(date.getMinutes()) + (seconds ? ":" + pad(date.getSeconds()) : "");
}

export function dateText(timestamp: number | undefined, seconds = false) {
  if (!timestamp) return "";
  const date = new Date(timestamp * 1000);
  const day = String(date.getFullYear()).padStart(4, "0") + "-" + pad(date.getMonth() + 1) + "-" + pad(date.getDate());
  return day + " " + clockText(timestamp, seconds);
}

function formatInterval(seconds: number) {
  return seconds % 60 === 0 ? seconds / 60 + "m" : seconds + "s";
}

export function signInStateText(session?: ISession) {
  if (!session) return "Unavailable";
  if (stopped(session.status)) return "Not monitored";
  if (session.sign_in_state === "needs_sign_in" || session.status === "needs_sign_in") return "Sign-in required";
  if (session.sign_in_state === "verified") return "Verified";
  if (session.sign_in_state === "pending_verification") return "Verification pending";
  return "No validated check";
}

export function checkStateText(session?: ISession) {
  if (!session) return "Unavailable";
  if (session.check_state === "active") return "Active (every " + formatInterval(session.refresh_seconds) + ")";
  if (session.check_state === "paused_for_control") return "Paused (control active)";
  if (session.check_state === "paused") return "Paused";
  if (session.refresh_seconds > 0) return "Active (every " + formatInterval(session.refresh_seconds) + ")";
  return session.ready_selector ? "Paused" : "Unconfigured";
}

export function lastCheckText(session?: ISession) {
  if (!session) return "—";
  const resultNames: Record<string, string> = {
    verified: "Verified",
    unverified_selector: "Selector matched (unverified)",
    handoff_unverified: "Handed back (no validated check)",
    needs_sign_in: "Sign-in required",
    failed: "Check failed",
  };
  const result =
    resultNames[session.last_check_result ?? ""] ??
    (session.last_synced ? "Synced" : session.last_checked ? "Checked" : "Not checked yet");
  return session.last_checked ? result + " · " + dateText(session.last_checked) : result;
}

export function browserStateText(session?: ISession) {
  if (!session) return "Unavailable";
  if (stopped(session.status)) return "Closed";
  if (session.status === "private")
    return "Locked in private control" + (session.controller ? " (" + session.controller + ")" : "");
  if (session.status === "error") return "Check failed" + (browserRunning(session) ? " · Browser running" : "");
  if (session.status === "active") return "Active" + (session.controller ? " · " + session.controller : "");
  return browserRunning(session) ? "Browser running" : "Idle · No active browser";
}

export function cardCheckHint(session: ISession) {
  if (session.check_state === "active" || (session.refresh_seconds > 0 && !session.check_state)) {
    return "Checks " + formatInterval(session.refresh_seconds);
  }
  if (session.check_state === "paused" || session.check_state === "paused_for_control") {
    return "Checks paused";
  }
  return "No login check";
}

export function siteHost(session?: ISession) {
  if (!session?.url) return "";
  try {
    return new URL(session.url).hostname;
  } catch {
    return "";
  }
}
