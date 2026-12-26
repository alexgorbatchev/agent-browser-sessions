`agent-browser-sessions` gives a scheduled job access to an account through a persistent Chromium desktop. You sign in through a web dashboard and grant an agent access to a named profile. The agent can return for its next job using the same grant.

# What It Does

- **Persistent sign-in.** Each session has its own Chromium profile on disk. An operator can take control to handle a website login or MFA prompt.
- **One controller per browser.** An agent acquires a renewable lease for a job. Other authorized users can watch. Operator takeover immediately invalidates the agent's lease.
- **Session overview.** Visible thumbnails update roughly once per second. Open a session to watch the full-size view or take private control. On phones and narrow screens, private control opens in a portrait mobile viewport with one-finger scrolling, a smart keyboard and autofill bar, native dropdown pickers, popup/tab switching, a full-screen mode with a floating exit control (leaving the phone's back button for browser navigation), and a one-tap toggle back to the full desktop viewer (where Pan and Fit remain available).
- **Scheduled checks.** Each profile can revisit a page and look for an element visible after login. That selector alone decides whether the session is still signed in: when it is missing, the broker pauses the session for sign-in. Page content such as login forms never changes the sign-in state.

# How It Works

1. Create a profile with the URL you want the agent to start from. For an authenticated account, choose a page that requires sign-in.
2. Open that profile in the dashboard, take private control, sign in, and finish the handoff. Use an account with only the website permissions the job needs.
3. Give the job an agent token scoped to that profile. Each run acquires a lease, reads or interacts with the page according to its grant, then releases the lease. Your own scheduler runs the job and stores its results.

# How it Really Works

- The server launches [Clearcote](https://github.com/clearcotelabs/clearcote-browser) (patched stealth Chromium) directly on a private virtual display for each profile and stores the browser data, per-profile fingerprint seed, and account cookies in the profile volume. Private control opens a live Selkies desktop stream on wide screens, or a portrait mobile viewport stream over `/desktop/<id>/mobile` on phones (restoring the 1280×800 desktop viewport automatically when switching to Desktop or releasing control). Protect backups of this volume like the accounts it contains.
- The standing grant survives jobs and service restarts. Each lease must be renewed within 90 seconds, with a maximum of one hour for an agent and 30 minutes for private control. The server rejects stale leases. The operator can preview sessions that await sign-in. A pending sign-in does not lock agents out: an agent can still acquire the session, inspect it and settle the sign-in by verifying a selector check. During private control, only the active controller can see the browser.
- The dashboard supports two operator auth modes. By default it asks for the access token and remembers it and the active filter in the current browser tab (**Disconnect** clears the tab's connection and abandons private control). When external proxy authentication is configured (`SESSIONS_SIGN_IN_BASE`, `SESSIONS_GATEWAY_USER`, `SESSIONS_GATEWAY_KEY`), dashboard authentication is delegated externally to your reverse proxy / identity provider and the browser never prompts for an admin token. Reloading restores the current view and reconnects private control if its lease is still valid; closing the tab stops renewal, so the lease expires within 90 seconds.
- The optional scheduled check runs when the browser is free. Choose a ready selector specific to the signed-in account. A scheduled visit can keep an idle login active on sites that permit it. Sites can still expire or revoke a login and demand MFA. The remote viewer supports web forms. Sign-in that requires a physical security key or a native device prompt needs a compatible alternative offered by the site.
- Profile URLs use public HTTPS on port 443. Agent navigation and page reads are scoped to the configured origin. Granting input allows actions with the account's website permissions, including submitting forms.

# Prerequisites

- A Linux container host with Docker Compose and kernel support for Chromium's user-namespace sandbox. Use HTTPS when accessing the service remotely.
- If you use a reverse proxy, pass HTTP and WebSocket upgrades to the same service. The packaged [Selkies viewer](https://github.com/selkies-project/selkies/tree/2.3.0) needs no additional network port.
- The examples use a POSIX shell, OpenSSL, and `jq`.

# Installation

Download the tagged source distribution and start the service in its extracted directory. The Compose file builds the image and binds it to loopback.

```sh
curl -fL https://github.com/alexgorbatchev/agent-browser-sessions/archive/refs/tags/v0.1.38.tar.gz | tar xz
cd agent-browser-sessions-0.1.38
(umask 077 && set -C && printf 'SESSIONS_ADMIN_TOKEN=%s\n' "$(openssl rand -hex 32)" > .env)
docker compose up --build -d
```

On Linux amd64, you can replace `build: .` in Compose with `image: ghcr.io/alexgorbatchev/agent-browser-sessions:v0.1.38`, keep the supplied sandbox profile and volume settings, and start the service with `docker compose up -d`.

Download the CLI archive for your OS and architecture, extract it, and put the executable on your PATH. The optional agent skill installs with `npx skills add alexgorbatchev/agent-browser-sessions --skill agent-browser-sessions`. [CLI releases](https://github.com/alexgorbatchev/agent-browser-sessions/releases)

# Quick Start

Open `http://127.0.0.1:8080` and connect with the operator token in `.env`. To try the control flow using a public example page, run these commands from the distribution directory.

```sh
. ./.env
export BROWSER_SESSIONS_URL=http://127.0.0.1:8080
export BROWSER_SESSIONS_TOKEN="$SESSIONS_ADMIN_TOKEN"
agent-browser-sessions create example --label Example --url https://example.com
export BROWSER_SESSIONS_LEASE="$(agent-browser-sessions --json acquire example | jq -er .lease_id)"
agent-browser-sessions read example
agent-browser-sessions release example
unset BROWSER_SESSIONS_LEASE
```

# Configuration

| Setting | Where | Purpose |
| --- | --- | --- |
| `SESSIONS_ADMIN_TOKEN` | Server | Required operator credential, at least 32 bytes. |
| `SESSIONS_SIGN_IN_BASE` | Server | Optional HTTPS origin for externally authenticated dashboard access and human sign-in links. |
| `SESSIONS_GATEWAY_USER` | Server | Expected authenticated owner identity (`X-Forwarded-User`) from the trusted proxy. Required with `SESSIONS_SIGN_IN_BASE`. |
| `SESSIONS_GATEWAY_KEY` | Server and proxy | Distinct secret of at least 32 bytes (`X-Sessions-Gateway`) for validating proxy headers. Required with `SESSIONS_SIGN_IN_BASE`. |
| `SESSIONS_AGENTS_FILE` | Server | Path to the JSON array of standing grants. The server reads it at startup. |
| `SESSIONS_AGENTS_JSON` | Server | Optional JSON array of additional standing grants, read at startup. Names and tokens must be unique across both sources. |
| `SESSIONS_SELKIES` | Server | Optional path to the Selkies executable. Defaults to `selkies` on the runtime path. |
| `SESSIONS_NOTIFICATION_WEBHOOK` | Server | Optional HTTP endpoint for sign-in notifications. It receives the event ID and profile ID. Deduplicate retries using the `Idempotency-Key` header. |
| `TZ` | Server | Optional IANA timezone (for example `America/Los_Angeles`) forwarded to Clearcote so browser timezone matches the deployment's egress region. |
| `BROWSER_SESSIONS_URL` | CLI | Service URL. Defaults to `http://127.0.0.1:8080`. |
| `BROWSER_SESSIONS_TOKEN` | CLI | Operator credential for setup or a scoped agent credential for jobs. |
| `BROWSER_SESSIONS_LEASE` | CLI | Lease ID returned by `acquire`. Set only for the current job. |

To authorize an unattended job, generate a separate random token and create `agents.json` with the following structure. Keep the file readable by the container's service user (UID 10001) and restrict other access.

```json
[
  {
    "name": "spending",
    "token": "<separate randomly generated 32-byte secret>",
    "sessions": ["orders"],
    "allow_input": false
  }
]
```

Add a `compose.override.yaml` next to the distribution Compose file, then run `docker compose up -d --force-recreate` to load the grants. Set the job's CLI token to its own credential. To revoke access, remove the grant and recreate the service. The named volume retains the profiles.

```yaml
services:
  sessions:
    environment:
      SESSIONS_AGENTS_FILE: /etc/sessions/agents.json
    volumes:
      - ./agents.json:/etc/sessions/agents.json:ro
```

Use `--refresh-seconds` and `--ready-selector` when creating a profile to enable scheduled checks. Choose the site's authenticated landing page and a CSS selector visible on that page. Set `allow_input` to `true` only for jobs that need to click elements, scroll, or fill fields. Set `allow_eval` to `true` only for trusted grants permitted to evaluate arbitrary async JavaScript on the profile's origin.

For agents that set up profiles, set `allow_provision` on the agent grant. A provisioning grant can start or resume a private profile setup and use the profiles it creates. Choose a distinct name for each agent and keep that name stable when rotating its token. Removing the grant revokes access to its profiles.

Set `manage_existing` alongside `allow_provision` to let the agent change scheduled checks on profiles explicitly listed in its grant. By default an agent can configure checks only on profiles it provisioned.

Run `agent-browser-sessions provision ID --label NAME --url URL` with a stable ID and HTTPS starting page. Retrying the same ID and URL returns the existing profile. Give the operator the returned `sign_in_url`. After they finish, acquire a lease, navigate to a read-only account page on the same origin, and run `check-candidates ID`. Choose a selector that identifies a signed-in user and run `enable-checks ID URL SELECTOR`. The broker enables a check every 15 minutes once the selector is visible in the authenticated browser and absent in a clean one. Verifying the check also clears a pending sign-in. Release the lease. Periodic checks pause while a session is controlled and keep running while it awaits sign-in; the first passing check clears the pending sign-in. Website session expiry still applies.

## External dashboard authentication and sign-in links

Operator authentication for the web dashboard and per-session sign-in links can be delegated externally to an authenticating reverse proxy (for example forward-auth backed by PocketID, Authelia, or Authentik) instead of entering `SESSIONS_ADMIN_TOKEN` in the browser.

Configure the reverse proxy to enforce identity-provider login on `/`, `/index.html`, and `/sign-in/` on the HTTPS origin configured in `SESSIONS_SIGN_IN_BASE`. After authenticating the caller, the proxy must overwrite `X-Forwarded-User` with the verified owner identity (`SESSIONS_GATEWAY_USER`) and `X-Sessions-Gateway` with its dedicated shared secret (`SESSIONS_GATEWAY_KEY`), and preserve the browser's `Origin` header.

Keep `/api/` and `/health` separate from proxy forward-auth: CLI and agent bearer routes never trust proxy headers and continue authenticating exclusively with bearer tokens. Keep `/desktop/` and `/watch/` on the same origin; their path-scoped `HttpOnly` browser cookies depend on a valid human lease or watch ticket.

With external auth configured, opening `/` loads the full operator dashboard directly without a token prompt, and opening `/sign-in/<id>` opens a single-session handoff view for the authenticated owner. Link previews can fetch a sign-in link without taking control. The person completes sign-in in the private browser and selects **Done signing in**.

## Manage an existing session

Open a session and choose **Status → Edit session** as an operator while nobody controls the browser. Change the name, starting page, check page, selector or interval without replacing the profile. The ID and origin stay fixed. Leave the interval blank to pause scheduled checks. A new check target or selector clears the previous verification. Verify the selector against a signed-out browser with `enable-checks` before relying on it.

**Status → Pause** closes the browser, disconnects viewers and suspends browser access, checks and sign-in alerts. The session stays on the dashboard and you can still edit it. **Resume** re-enables access and requests a fresh check if the schedule is enabled. The last result remains visible while verification is pending. Checks that were already disabled stay disabled. Some sites may require sign-in again after the browser closes.

**Status → Archive** also moves the session off the main list. Open **Archive** beside the session count and choose a session to **Restore** it. A previously paused session stays paused. Both actions retain the profile, history and grants. Release any active control lease before changing status.

Operators can use `edit ID --label "New name"` to rename a session without changing its other settings. Supply any combination of `--label`, `--url`, `--check-url`, `--ready-selector` and `--refresh-seconds`. An empty check URL selects the starting page. An interval of zero disables scheduled checks. The equivalent API request is `PATCH /api/sessions/ID` with only the fields to change, for example `{"label":"New name"}`. Set `check_url` to `null` to use the starting page.

Use `pause ID`, `resume ID`, `archive ID` and `restore ID` with the CLI, or send `POST /api/sessions/ID/lifecycle` with an action such as `{"action":"pause"}`. The CLI and API list all sessions in scope, including archived ones. **Activity → Sign-in history** shows status changes and browser closures alongside the checks.

## Activity history

Each session card shows **Last accessed** and **Last refreshed** in the browser's local time. Access includes taking control, using the browser, and connecting a viewer. Refresh time records a completed scheduled check or a reload during sign-in verification or private handoff. A dash means no timestamp was recorded. The session list API returns the two timestamps as Unix seconds or `null`.

Open **Activity** in the dashboard to review all visible sessions on their own page (`#/activity`). Open **Activity** from a session to filter to that profile (`#/sessions/ID/activity`). Both pages can be bookmarked and survive reload. Each event includes the time, actor, operation, outcome and a safe failure reason when available. Repeated status reads and preview requests within the same minute share a row with a request count and last-seen time.

Choose **Activity → Sign-in history** to compare the last successful observation with the first check that required sign-in. The broker records completed scheduled checks and checks after private control, including missing elements, changes of origin and checks that could not run. A missing element can mean the page changed. A failed check leaves the login unknown. Neither tells you the site's reason or exact logout time. Earlier checks cannot be reconstructed. Private control and explicit requests can also mark a session as needing sign-in. Browser starts and idle shutdowns appear in the same history. The broker closes an unattended browser after 10 minutes of inactivity, so a 15-minute check may open a fresh process with the same saved profile.

The audit database lives under `SESSIONS_DATA_DIR` and survives broker restarts. It records session creation, provisioning, reads and settings updates, as well as credential checks, lease operations, viewer access and browser action types. It starts recording when the new broker starts. The broker has no session deletion operation. Audit entries omit request payloads, URLs, page contents, tokens and lease IDs.

Read the same history with `agent-browser-sessions logs orders --category sign-in`, MCP `list_session_events`, or authenticated `GET /api/audit`. The API and MCP accept optional `session_id`, `category` (`session`, `access` or `sign_in`), `limit` (1–200, default 50) and `before`. Results contain newest-first `events` and `next_before`. Pass a non-null `next_before` back as `before` with the same filters. Timestamps use Unix seconds.

Operators can read every event. Agents can read events for the profiles they currently have access to and their own events without a session ID. On Executor, use `tools.sessions.list_session_events` with the existing Sessions account.

## MCP clients

Configure the client to launch `agent-browser-sessions mcp` over stdio. Supply `BROWSER_SESSIONS_URL` and a scoped `BROWSER_SESSIONS_TOKEN` in the launcher environment. Acquiring an agent lease returns `lease_id` plus an ephemeral, read-only `view_token` and `frame_url` (`GET /api/sessions/ID/frame` with `Authorization: Bearer <view_token>`) for downloading raw PNG frames without exposing standing credentials or pulling base64 into model context. The `view_token` is valid only for that session while the lease is active and stops working on release, expiry, operator takeover, or sign-in challenge. Desktop input via `visual_browser_action` requires both `allow_input` and `allow_visual_input` and a single open page tab.

When a site requests sign-in or human verification, pause with `request_sign_in` and give the operator its private link. If a failed selector check has already flagged the session, `get_session` returns the link. The operator controls the same browser in the dashboard. The agent acquires a fresh lease after the operator releases control.

Programmatic access is enabled by default on new profiles; an operator can disable or re-enable it when creating a profile or with `PUT /api/sessions/ID/programmatic` (`{"enabled":false}` or `{"enabled":true}`). Apply the change when no lease is active. `programmatic_browser_action` supports `snapshot` and `click` using an element reference from that lease's snapshot. It uses `agent-browser` and attaches over the broker's loopback interface. Page commands and scheduled checks continue to use a private pipe inside the broker.

For Streamable HTTP, run `agent-browser-sessions mcp --listen 127.0.0.1:8081` and connect to `http://127.0.0.1:8081/mcp` with the same scoped bearer token. On a private container network, bind to the container interface with `--listen 0.0.0.0:8081` and add `--host NAME` for the private DNS name clients use. The server image includes the CLI and can run this command in a separate container. Use one bridge and scoped grant per trust boundary. Keep it on the private network or behind an HTTPS proxy. The operator opens sign-in links on the separate dashboard origin.

# Development

Install Rust, Just 1.60.0, Bun 1.5.0 and Node.js 24 with npm. Run `just setup` to fetch the locked dependencies and install Chromium. Docker Compose builds the dashboard and the broker in separate stages and needs no local JavaScript toolchain.

- `just dashboard` opens the component workbench in Storybook. The dashboard uses the published workspace shadcn components and theme.
- `just check` runs Rust checks, dashboard formatting and linting, type and unused-code checks, Storybook interactions and Playwright workflows. Use `just test-affected origin/main` for checks scoped to changed inputs.
- `just browser-tests coverage` requires at least 90% line and function coverage across the dashboard's runtime TypeScript. It excludes stories, type declarations, build scripts and bundled dependencies.
- `dashboard/glossary/site` is a visual glossary that names each part and state of the dashboard. Serve the directory over HTTP to read it. `just dashboard glossary` refreshes its pictures and needs FFmpeg; `just dashboard glossary-check` is part of `just check` and needs `ffprobe`.
- `just build` builds release binaries and dashboard assets. Use `just dashboard build` to update just the static files served by a local broker.

# Third-party notices

The server image includes [Clearcote v0.1.0-pre.26](https://github.com/clearcotelabs/clearcote-browser/tree/v0.1.0-pre.26) (Chromium 151.0.7922.108 open build) under the [BSD 3-Clause License](https://github.com/clearcotelabs/clearcote-browser/blob/v0.1.0-pre.26/LICENSE).

The server image includes [Selkies 2.3.0](https://github.com/selkies-project/selkies/tree/2.3.0) under the [Mozilla Public License 2.0](https://github.com/selkies-project/selkies/blob/2.3.0/LICENSE).

The server image includes [agent-browser 0.45.0](https://github.com/vercel-labs/agent-browser/tree/v0.45.0) under the [Apache License 2.0](https://github.com/vercel-labs/agent-browser/blob/v0.45.0/LICENSE) and [Debian's TigerVNC scraping server](https://packages.debian.org/trixie/tigervnc-scraping-server).

The Chromium seccomp profile comes from Playwright v1.65.2. It adds the `clone3` fallback and file and process calls from Docker's default profile that current `runc` releases need on arm64. [Apache License 2.0](distribution/LICENSE-playwright) · [Upstream notice](distribution/NOTICE-playwright)
