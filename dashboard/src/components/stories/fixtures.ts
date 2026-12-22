import { SessionClient } from "../../client";
import type { Fetcher, IAudit, ISession, IState } from "../../types";
import type { ConnectMobile } from "../../mobile";

export const fixture_idle: ISession = {
  id: "books",
  label: "Book orders",
  url: "https://orders.example.com/account",
  check_url: null,
  control_mode: "none",
  status: "idle",
  ready_selector: "#orders",
  refresh_seconds: 900,
  check_state: "active",
  sign_in_state: "verified",
  last_checked: 1700000000,
  last_check_result: "verified",
  last_accessed: 1700000000,
};
export const fixture_private: ISession = {
  ...fixture_idle,
  id: "payroll",
  label: "Payroll",
  status: "private",
  control_mode: "private",
  controller: "Operator",
  check_state: "paused_for_control",
};
export const fixture_pending: ISession = { ...fixture_idle, status: "needs_sign_in", sign_in_state: "needs_sign_in" };
export const fixture_archive: ISession = {
  ...fixture_idle,
  id: "projects",
  label: "Projects",
  status: "archived",
  check_state: "paused",
};
export const fixture_state: IState = {
  role: "operator",
  isGateway: true,
  isConnecting: false,
  filter: "",
  sessions: [fixture_idle, fixture_private, fixture_archive],
  view: { isActivity: false, isArchive: false, isHandoff: false, id: fixture_idle.id },
  hasLoaded: true,
  notice: "",
  listError: "",
  watchError: "",
  hasControl: false,
  isChanging: false,
  isReconnecting: false,
  expired: "",
  viewerKey: 0,
};
export const fixture_handoff: IState = {
  ...fixture_state,
  view: { ...fixture_state.view, isHandoff: true },
  sessions: [fixture_pending],
};
export const fixture_audit: IAudit = {
  events: [
    {
      summary: "Read session status",
      actor: "Operator",
      source: "gateway",
      session_id: "books",
      outcome: "succeeded",
      count: 2,
      timestamp: 1700000000,
      last_timestamp: 1700000001,
      status: 200,
    },
  ],
  next_before: null,
};
export const fixture_fetch: Fetcher = async (path) => {
  if (path.endsWith("/whoami")) return Response.json({ role: "operator" });
  if (path.includes("/audit?")) return Response.json(fixture_audit);
  if (path.endsWith("/thumbnail")) return new Response(null, { status: 204 });
  return Response.json(fixture_state.sessions);
};
export function factory_client(fetcher: Fetcher = fixture_fetch): SessionClient {
  return new SessionClient(fetcher);
}
export const fixture_stream: ConnectMobile = ({ receive }) => {
  receive({ type: "meta", url: "https://orders.example.com/account", tabs: [], canBack: true, canForward: false });
  return {
    send: (command) => {
      if (command.type === "nav")
        receive({ type: "meta", url: "https://orders.example.com/", tabs: [], canBack: false, canForward: true });
      if (command.type === "key" && command.key === "Tab")
        receive({ type: "focus", kind: "input", label: "Email", inputType: "email" });
    },
    close: () => {},
  };
};
