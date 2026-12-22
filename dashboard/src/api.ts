import type { IThumbnail, IWatch, Fetcher } from "./types";

interface IRequest {
  method?: "GET" | "POST" | "PATCH";
  body?: object;
  lease?: string;
  keepalive?: boolean;
}
export class BrokerError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message);
  }
}
export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : "The browser service is unavailable.";
}
export function statusOf(error: unknown): number {
  return error instanceof BrokerError ? error.status : 0;
}
export function base(id: string): string {
  return "/api/sessions/" + encodeURIComponent(id);
}

export class Broker {
  constructor(private readonly fetcher: Fetcher = window.fetch.bind(window)) {}
  private credential = "";
  isGateway = true;

  authenticate(token: string): void {
    this.credential = token;
    this.isGateway = !token;
  }
  private async send(
    path: string,
    { method = "GET", body, lease, keepalive = false }: IRequest = {},
    isThumbnail = false,
  ) {
    const headers = new Headers();
    if (!this.isGateway) headers.set("Authorization", "Bearer " + this.credential);
    if (lease) headers.set("X-Session-Lease", lease);
    if (body !== undefined) headers.set("Content-Type", "application/json");
    const response = await this.fetcher(this.isGateway ? "/sign-in" + path : path, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      cache: "no-store",
      credentials: "same-origin",
      redirect: "error",
      keepalive,
    });
    if (response.status === 204 || (isThumbnail && response.status === 423)) return null;
    if (!response.ok) {
      const data = await response.json().catch(() => null);
      throw new BrokerError(
        typeof data?.error === "string" ? data.error : "Request failed (" + response.status + ").",
        response.status,
      );
    }
    return response;
  }
  async request<T>(path: string, options?: IRequest): Promise<T> {
    const response = await this.send(path, options);
    if (!response) throw new Error("Empty response from the browser service.");
    return response.json();
  }
  async watch(id: string): Promise<IWatch | null> {
    const response = await this.send("/watch/" + encodeURIComponent(id) + "/ticket", { method: "POST", body: {} });
    return response ? response.json() : null;
  }
  async thumbnail(id: string): Promise<IThumbnail | null> {
    const response = await this.send(base(id) + "/thumbnail", {}, true);
    return response
      ? { blob: await response.blob(), captured: Number(response.headers.get("X-Frame-Captured-At")) }
      : null;
  }
  async command(path: string, options: IRequest): Promise<void> {
    await this.send(path, options);
  }
}
