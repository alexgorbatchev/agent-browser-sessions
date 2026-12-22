export type Status = "active" | "idle" | "needs_sign_in" | "private" | "error" | "paused" | "archived";
export type Change = "pause" | "resume" | "archive" | "restore";
export interface ISettings {
  label: string;
  url: string;
  check_url: string | null;
  ready_selector: string;
  refresh_seconds: number;
}
export interface ISession extends ISettings {
  id: string;
  status: Status;
  paused?: boolean;
  controller?: string | null;
  browser_running?: boolean;
  control_mode: "agent" | "private" | "none";
  sign_in_state: string;
  check_state: string;
  last_check_result?: string;
  last_synced?: number;
  last_checked?: number;
  last_accessed?: number;
  last_refreshed?: number;
}
export interface IEvent {
  timestamp: number;
  last_timestamp: number;
  count: number;
  actor?: string;
  actor_role?: string;
  session_id?: string;
  source: "gateway" | "bearer" | "viewer" | "scheduler";
  summary: string;
  detail?: string;
  reason?: string;
  outcome: "succeeded" | "denied" | "failed" | "verified" | "unverified_selector" | "needs_sign_in";
  status: number;
}
export interface IAudit {
  events: IEvent[];
  next_before: number | null;
}
export interface ILease {
  id: string;
  key: string;
}
export interface IWatch {
  url: string;
  expires_at: number;
}
export interface IThumbnail {
  blob: Blob;
  captured: number;
}
export type Attempt = { phase: "opening"; isSlow: boolean } | { phase: "failed"; title: string; text: string };
export interface IView {
  id?: string;
  isActivity: boolean;
  isArchive: boolean;
  isHandoff: boolean;
}
export interface IState {
  view: IView;
  role: string;
  isGateway: boolean;
  isConnecting: boolean;
  filter: string;
  sessions: ISession[];
  hasLoaded: boolean;
  notice: string;
  listError: string;
  watch?: IWatch;
  watchError: string;
  hasControl: boolean;
  isChanging: boolean;
  isReconnecting: boolean;
  expired: string;
  attempt?: Attempt;
  viewerKey: number;
}
export interface ITab {
  token?: string;
  control?: ILease;
  filter?: string;
}
export interface IAccount {
  role: string;
}
export interface IGrant {
  lease_id: string;
}
export type Fetcher = (input: string, options: RequestInit) => Promise<Response>;
export type Listener = () => void;
