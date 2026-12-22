import { canWatch, checkStateText, lastCheckText, masked, names, signInStateText, siteHost, stopped } from "./format";
import type { ISession, IState } from "./types";

interface IPresentation {
  mode: string;
  variant?: "destructive" | "success" | "outline" | "warning" | "secondary";
  title?: string;
  message?: string;
  meta?: string;
  busy?: boolean;
  action?: string;
}
function handoff(state: IState, session: ISession): IPresentation {
  const { attempt } = state;
  const meta = siteHost(session);
  if (attempt?.phase === "opening")
    return {
      mode: "Opening",
      title: "Opening private browser…",
      message: attempt.isSlow ? "Still waiting for the browser service." : "",
      meta,
      busy: true,
    };
  if (attempt?.phase === "failed")
    return {
      mode: "Failed",
      variant: "destructive",
      title: attempt.title,
      message: attempt.text,
      meta,
      action: "Try again",
    };
  if (session.status === "needs_sign_in")
    return {
      mode: "Sign-in required",
      variant: "warning",
      title: "Sign-in required",
      message: "Open the private browser to complete sign-in.",
      meta,
      action: "Open sign-in",
    };
  if (session.status === "private")
    return {
      mode: "Locked",
      variant: "secondary",
      title: "Sign-in is open in another tab",
      message: "Only the active operator tab can see or control the private browser.",
    };
  if (session.status === "error")
    return {
      mode: "Check failed",
      variant: "destructive",
      title: "Check failed",
      message: "The browser hit an error. Tell the agent and close this tab.",
      meta: "Last check: " + lastCheckText(session),
      action: "Take control",
    };
  const title =
    session.sign_in_state === "verified"
      ? "Sign-in verified"
      : session.sign_in_state === "pending_verification"
        ? "Control handed back · Verification pending"
        : "Control handed back · No validated check";
  return {
    mode: "Handed back",
    variant: "success",
    title,
    message: "The agent can resume. You can close this tab.",
    action: "Take control",
  };
}
export function describe(state: IState, session?: ISession): IPresentation {
  const {
    view: { isHandoff },
    role,
    hasLoaded,
    hasControl,
    isChanging,
    expired,
    watch,
    watchError,
  } = state;
  if (!hasLoaded && !state.listError) return { mode: "Loading", title: "Loading session…", busy: true };
  if (!session || !hasLoaded)
    return {
      mode: "Unavailable",
      variant: "destructive",
      title: "Session unavailable",
      message: state.listError || "This session could not be loaded.",
    };
  if (stopped(session.status))
    return {
      mode: names[session.status],
      variant: "secondary",
      title: session.status === "archived" ? "Session archived" : "Session paused",
      message: "Browser access, checks and alerts are off. The saved profile and history are intact.",
      meta: session.status === "archived" && session.paused ? "This session will stay paused when restored." : "",
    };
  if (hasControl && isChanging) return { mode: "Releasing", title: "Releasing control…", busy: true };
  if (hasControl)
    return {
      mode: isHandoff ? "Private sign-in" : "Private control",
      action: isHandoff ? "Done signing in" : "Release control",
    };
  if (expired)
    return {
      mode: "Control expired",
      variant: "warning",
      title: "Private control expired",
      message: expired,
      meta: signInStateText(session) + " · Checks: " + checkStateText(session),
      action:
        session.status === "private"
          ? undefined
          : isHandoff && session.status === "needs_sign_in"
            ? "Open sign-in"
            : "Take control",
    };
  if (isHandoff) return handoff(state, session);
  if (session.status === "private")
    return {
      mode: "Locked",
      variant: "secondary",
      title: "Private control active",
      message: "Another operator controls this browser. Live preview is hidden until control is released.",
      meta: "Checks: " + checkStateText(session),
    };
  if (masked(session.status, role))
    return {
      mode: "Sign-in required",
      variant: "warning",
      title: "Preview hidden",
      message: "This session requires operator sign-in. Non-operator viewers cannot view or control it.",
    };
  const action = role === "operator" ? "Take control" : undefined;
  if (!canWatch(session, role))
    return {
      mode: names[session.status],
      variant: "outline",
      title: "No active browser",
      message: action
        ? "Take control to open this browser, or wait for an agent."
        : "This profile is idle with no active browser.",
      meta:
        "Sign-in: " +
        signInStateText(session) +
        " · Checks: " +
        checkStateText(session) +
        " · Last check: " +
        lastCheckText(session),
      action,
    };
  if (watch) return { mode: "Watching", variant: "success", action };
  if (watchError)
    return { mode: "Unavailable", variant: "destructive", title: "Viewer unavailable", message: watchError, action };
  return { mode: "Connecting", title: "Connecting live viewer…", busy: true, action };
}
