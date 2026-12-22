import { base, Broker, errorText, statusOf } from "./api";
import { canWatch, stopped } from "./format";
import type { Change, Fetcher, IAccount, IGrant, ILease, ISession, IState, ITab, IView, Listener } from "./types";

function route(): IView {
  const handoff = location.pathname.match(/^\/sign-in\/([a-z0-9-]{1,64})$/)?.[1];
  const match = location.hash.match(/^#\/sessions\/([a-zA-Z0-9_-]+)(\/activity)?$/);
  return {
    id: handoff ?? match?.[1],
    isHandoff: Boolean(handoff),
    isActivity: !handoff && (location.hash === "#/activity" || Boolean(match?.[2])),
    isArchive: !handoff && location.hash === "#/archive",
  };
}
function initial(): IState {
  return {
    view: route(),
    role: "",
    isGateway: true,
    isConnecting: true,
    filter: "",
    sessions: [],
    hasLoaded: false,
    notice: "",
    listError: "",
    watchError: "",
    hasControl: false,
    isChanging: false,
    isReconnecting: false,
    expired: "",
    viewerKey: 0,
  };
}
function readTab(key: string): ITab {
  try {
    return JSON.parse(sessionStorage.getItem(key) ?? "{}") ?? {};
  } catch {
    return {};
  }
}
function abandon(broker: Broker, lease: ILease) {
  return broker.command(base(lease.id) + "/abandon", { method: "POST", body: {}, lease: lease.key, keepalive: true });
}
function renew(broker: Broker, lease: ILease) {
  return broker.command(base(lease.id) + "/renew", { method: "POST", body: {}, lease: lease.key });
}
const expiredMessage = "Private control expired or ended. Take control again to continue.";

export class SessionClient {
  private state = initial();
  private readonly tabKey = this.state.view.isHandoff
    ? "browser-sessions.sign-in." + this.state.view.id
    : "browser-sessions.dashboard";
  private readonly listeners = new Set<Listener>();
  private token = "";
  private lease?: ILease;
  private autoOpen = this.state.view.isHandoff;
  private revision = 0;
  private polling?: number;
  private watching?: number;
  private renewal?: number;
  private watchTimer?: number;
  broker: Broker;

  constructor(private readonly fetcher?: Fetcher) {
    this.broker = new Broker(fetcher);
  }
  subscribe = (listener: Listener) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };
  snapshot = () => this.state;
  private patch(change: Partial<IState>) {
    this.state = { ...this.state, ...change };
    for (const listener of this.listeners) listener();
  }
  private save() {
    try {
      if (this.state.role)
        sessionStorage.setItem(
          this.tabKey,
          JSON.stringify({ token: this.token, control: this.lease, filter: this.state.filter }),
        );
      else sessionStorage.removeItem(this.tabKey);
    } catch {
      /* Storage can be disabled. This connection can still be used until reload. */
    }
  }
  start = () => {
    const saved = readTab(this.tabKey);
    void this.connect(this.state.view.isHandoff ? "" : (saved.token ?? ""), saved);
    const tick = () => {
      if (!document.hidden) void this.refresh();
    };
    const visibility = () => {
      if (document.hidden) return;
      if (this.state.watch && Date.now() >= this.state.watch.expires_at * 1000) this.stopWatch();
      tick();
    };
    const restore = (event: PageTransitionEvent) => {
      if (event.persisted) location.reload();
    };
    const interval = window.setInterval(tick, 1000);
    window.addEventListener("hashchange", this.navigate);
    document.addEventListener("visibilitychange", visibility);
    window.addEventListener("pageshow", restore);
    return () => {
      this.revision++;
      window.clearInterval(interval);
      window.clearInterval(this.watchTimer);
      window.clearInterval(this.renewal);
      window.removeEventListener("hashchange", this.navigate);
      document.removeEventListener("visibilitychange", visibility);
      window.removeEventListener("pageshow", restore);
    };
  };
  async connect(token: string, saved: ITab = {}) {
    const stamp = ++this.revision;
    this.token = token;
    this.broker = new Broker(this.fetcher);
    this.broker.authenticate(token);
    const broker = this.broker;
    this.patch({ isConnecting: true, notice: "", isGateway: broker.isGateway });
    try {
      const { role } = await broker.request<IAccount>("/api/whoami");
      if (stamp !== this.revision) return;
      let expired = "";
      const lease = saved.control;
      if (role === "operator" && lease && lease.id === route().id && !route().isActivity) {
        this.autoOpen = false;
        try {
          await renew(broker, lease);
          if (stamp !== this.revision) return;
          if (lease.id === route().id && !route().isActivity) this.setLease(lease);
          else void abandon(broker, lease).catch(() => {});
        } catch (error) {
          if (![403, 404, 409, 423].includes(statusOf(error))) throw error;
          expired = "Private control is no longer available.";
        }
      }
      if (stamp !== this.revision) return;
      this.patch({
        view: route(),
        role,
        isConnecting: false,
        filter: saved.filter ?? "",
        expired,
        notice: expired,
        hasControl: Boolean(this.lease),
      });
      this.save();
      await this.refresh();
    } catch (error) {
      if (stamp !== this.revision) return;
      const fallback = broker.isGateway && !this.state.view.isHandoff && statusOf(error) === 404;
      this.signOut(
        fallback
          ? ""
          : broker.isGateway
            ? "Reload this page to reconnect through your identity provider."
            : errorText(error),
        !fallback && (!saved.token || statusOf(error) === 401),
        broker.isGateway && !fallback,
      );
    }
  }
  private signOut(notice: string, forget = true, isGateway = this.state.isGateway) {
    this.revision++;
    this.setLease();
    window.clearInterval(this.watchTimer);
    this.token = "";
    this.broker = new Broker(this.fetcher);
    this.patch({ ...initial(), watch: undefined, attempt: undefined, isGateway, isConnecting: false, notice });
    if (forget) this.save();
  }
  disconnect = () => {
    if (this.lease) void abandon(this.broker, this.lease).catch(() => {});
    this.signOut("");
  };
  async leaveHandoff() {
    if (this.lease) await abandon(this.broker, this.lease).catch(() => {});
    location.assign("/");
  }
  report = (error: unknown) => {
    if (statusOf(error) === 401)
      this.signOut(
        this.state.isGateway ? "Reload this page to reconnect through your identity provider." : errorText(error),
      );
    else this.patch({ notice: errorText(error) });
  };
  filter = (filter: string) => {
    this.patch({ filter });
    this.save();
  };
  private navigate = () => {
    if (!this.state.role || this.state.view.isHandoff) return;
    const view = route();
    this.revision++;
    window.clearInterval(this.watchTimer);
    if (this.lease && (view.id !== this.lease.id || view.isActivity)) {
      void abandon(this.broker, this.lease).catch(this.report);
      this.setLease();
      this.save();
    }
    this.patch({
      view,
      hasLoaded: view.id ? this.state.sessions.some((s) => s.id === view.id) : this.state.hasLoaded,
      watch: undefined,
      watchError: "",
      attempt: undefined,
      expired: "",
      notice: "",
      hasControl: Boolean(this.lease),
      isChanging: false,
      isReconnecting: false,
    });
    void this.refresh();
  };
  private selected() {
    return this.state.sessions.find((s) => s.id === this.state.view.id);
  }
  async refresh() {
    const { view, role, isChanging } = this.state;
    const stamp = this.revision;
    if (this.polling === stamp || !role || isChanging) return;
    this.polling = stamp;
    try {
      const sessions =
        view.isHandoff && view.id
          ? [await this.broker.request<ISession>(base(view.id))]
          : await this.broker.request<ISession[]>("/api/sessions");
      if (stamp !== this.revision) return;
      const session = sessions.find((s) => s.id === view.id);
      const closed = !session || stopped(session.status);
      if (closed && this.lease) {
        this.setLease();
        this.save();
      }
      const watchable =
        !view.isActivity && !view.isHandoff && !this.lease && !this.state.expired && canWatch(session, role);
      if (!watchable) window.clearInterval(this.watchTimer);
      this.patch({
        sessions,
        hasLoaded: true,
        listError: "",
        hasControl: Boolean(this.lease),
        watch: watchable ? this.state.watch : undefined,
        watchError: watchable ? this.state.watchError : "",
        expired: closed ? "" : this.state.expired,
        attempt: session?.status === "needs_sign_in" ? this.state.attempt : undefined,
      });
      if (watchable && !this.state.watch) void this.watch();
      if (
        this.autoOpen &&
        role === "operator" &&
        session?.status === "needs_sign_in" &&
        document.visibilityState === "visible" &&
        !("prerendering" in document && document.prerendering)
      )
        void this.control();
    } catch (error) {
      if (stamp !== this.revision) return;
      const status = statusOf(error);
      if (status === 401) this.report(error);
      else {
        const reason =
          status >= 500
            ? "The browser service returned an error (" + status + ")."
            : status
              ? errorText(error)
              : "The browser service is unreachable.";
        this.patch({ listError: reason + " Retrying automatically…" });
      }
    } finally {
      if (this.polling === stamp) this.polling = undefined;
    }
  }
  private stopWatch() {
    window.clearInterval(this.watchTimer);
    this.patch({ watch: undefined });
  }
  resumeWatch = () => {
    this.patch({ expired: "", notice: "" });
    void this.watch();
  };
  private async watch(force = false) {
    const { id, isHandoff, isActivity } = this.state.view;
    const stamp = this.revision;
    if (
      !id ||
      document.hidden ||
      this.watching === stamp ||
      this.lease ||
      isHandoff ||
      isActivity ||
      this.state.expired ||
      !canWatch(this.selected(), this.state.role)
    )
      return;
    this.watching = stamp;
    try {
      const watch = await this.broker.watch(id);
      if (stamp !== this.revision || !canWatch(this.selected(), this.state.role)) return;
      if (!watch) {
        this.stopWatch();
        return;
      }
      if (!watch.url) watch.url = "/watch/" + encodeURIComponent(id) + "/";
      this.patch({ watch, watchError: "", viewerKey: this.state.viewerKey + Number(force) });
      window.clearInterval(this.watchTimer);
      this.watchTimer = window.setInterval(() => void this.watch(), 20000);
    } catch (error) {
      if (stamp !== this.revision) return;
      this.stopWatch();
      if (statusOf(error) === 401) this.report(error);
      else this.patch({ watchError: errorText(error) });
    } finally {
      if (this.watching === stamp) this.watching = undefined;
    }
  }
  private setLease(lease?: ILease) {
    window.clearInterval(this.renewal);
    this.lease = lease;
    if (lease) {
      window.clearInterval(this.watchTimer);
      this.renewal = window.setInterval(() => {
        if (!document.hidden && !this.state.isChanging && !this.state.isReconnecting)
          void this.renewControl(lease, false);
      }, 20000);
    }
  }
  private loseLease(error: unknown) {
    this.setLease();
    this.save();
    this.patch({ hasControl: false, expired: [403, 404, 409].includes(statusOf(error)) ? expiredMessage : "" });
    this.report(error);
    void this.refresh();
  }
  private async renewControl(lease: ILease, force: boolean) {
    const stamp = this.revision;
    try {
      await renew(this.broker, lease);
      if (force && stamp === this.revision && this.lease === lease) this.patch({ viewerKey: this.state.viewerKey + 1 });
    } catch (error) {
      if (stamp !== this.revision || this.lease !== lease) return;
      if (!force || [403, 404, 409].includes(statusOf(error))) this.loseLease(error);
      else this.report(error);
    }
  }
  reconnect = async () => {
    if (this.state.isReconnecting || this.state.isChanging) return;
    const stamp = this.revision;
    this.patch({ isReconnecting: true, notice: "" });
    if (this.lease) await this.renewControl(this.lease, true);
    else await this.watch(true);
    if (stamp === this.revision) this.patch({ isReconnecting: false });
  };
  private async takeover(id: string, stamp: number) {
    const broker = this.broker;
    const request = broker.request<IGrant>(base(id) + "/takeover", { method: "POST", body: {} });
    if (!this.state.view.isHandoff) return request;
    const slow = window.setTimeout(() => {
      if (stamp === this.revision) this.patch({ attempt: { phase: "opening", isSlow: true } });
    }, 5000);
    let deadline: number | undefined;
    const timeout = new Promise<never>((_resolve, reject) => {
      deadline = window.setTimeout(() => reject(new DOMException("Opening timed out", "TimeoutError")), 30000);
    });
    try {
      return await Promise.race([request, timeout]);
    } catch (error) {
      if (error instanceof DOMException && error.name === "TimeoutError") {
        // A timed-out request can still grant control. Release only that grant, never a later retry.
        void request.then((grant) => abandon(broker, { id, key: grant.lease_id })).catch(() => {});
        if (stamp === this.revision)
          this.patch({
            attempt: {
              phase: "failed",
              title: "Opening timed out",
              text: "The browser service didn’t respond within 30 seconds.",
            },
          });
      } else if (stamp === this.revision && statusOf(error) !== 401) {
        const status = statusOf(error);
        this.patch({
          attempt: {
            phase: "failed",
            title: "Couldn’t open the private browser",
            text:
              status >= 500
                ? "The browser service returned an error (" + status + ")."
                : status
                  ? errorText(error)
                  : "Check your connection and try again.",
          },
        });
      }
      throw error;
    } finally {
      window.clearTimeout(slow);
      window.clearTimeout(deadline);
    }
  }
  control = async () => {
    const { view, role, isChanging } = this.state;
    const id = view.id;
    const session = this.selected();
    if (
      !id ||
      isChanging ||
      role !== "operator" ||
      !session ||
      stopped(session.status) ||
      (!this.lease && session.status === "private")
    )
      return;
    const stamp = ++this.revision;
    const broker = this.broker;
    this.autoOpen = false;
    this.patch({
      isChanging: true,
      isReconnecting: false,
      notice: "",
      expired: "",
      attempt: view.isHandoff && !this.lease ? { phase: "opening", isSlow: false } : undefined,
    });
    try {
      if (this.lease) {
        await broker.command(base(id) + "/release", { method: "POST", body: {}, lease: this.lease.key });
        if (stamp !== this.revision) return;
        this.setLease();
      } else {
        const grant = await this.takeover(id, stamp);
        const lease = { id, key: grant.lease_id };
        if (stamp !== this.revision) {
          await abandon(broker, lease);
          return;
        }
        this.setLease(lease);
      }
      this.save();
      this.patch({
        hasControl: Boolean(this.lease),
        watch: undefined,
        attempt: undefined,
        hasLoaded: Boolean(this.lease),
        isChanging: false,
      });
      await this.refresh();
    } catch (error) {
      if (stamp !== this.revision) return;
      this.patch({ isChanging: false });
      if (this.state.attempt?.phase === "failed") return;
      if (this.lease && [403, 404, 409].includes(statusOf(error))) this.loseLease(error);
      else if (this.lease && statusOf(error) === 423)
        this.patch({ notice: "The signed-in page is not ready. Finish signing in and check the configured selector." });
      else this.report(error);
    }
  };
  async change(action: Change) {
    const id = this.state.view.id;
    if (!id || this.state.isChanging) return;
    const stamp = ++this.revision;
    this.patch({ isChanging: true, notice: "" });
    try {
      const changed = await this.broker.request<ISession>(base(id) + "/lifecycle", {
        method: "POST",
        body: { action },
      });
      if (stamp === this.revision) {
        this.patch({ sessions: this.state.sessions.map((s) => (s.id === id ? changed : s)), watch: undefined });
      }
    } catch (error) {
      if (stamp === this.revision) this.report(error);
    } finally {
      if (stamp === this.revision) {
        this.patch({ isChanging: false });
        void this.refresh();
      }
    }
  }
}
