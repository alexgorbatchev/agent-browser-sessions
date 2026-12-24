# Development

Run `just check` for formatting, lint and workspace tests. Run the dashboard tests from `tests/dashboard` with `npm ci`, `npx playwright install chromium` and `npm test`. Use `just build` for release binaries and Docker Compose for a packaged browser smoke test.

Measure Rust line and function coverage separately for each workspace package with `cargo llvm-cov --locked -p PACKAGE --fail-under-lines 90 --fail-under-functions 90`. Use `agent-browser-sessions` for the CLI and `agent-browser-sessions-server` for the broker. The report covers package sources and excludes test fixtures. Run `npm run coverage` from `tests/dashboard` for first-party dashboard JavaScript.

The Linux service uses Xvfb and xauth for per-profile displays. Private control starts Selkies on a lease-owned Unix socket. Verify changes to the viewer against the packaged service.

The optional gateway routes (dashboard and human sign-in) trust the configured owner identity only when the authenticating proxy also supplies its separate gateway key. Keep agent bearer routes separate. Validate MCP changes over both CLI stdio and private Streamable HTTP with a scoped agent grant.

Keep service actions and authentication rules consistent across the server, CLI and dashboard. When the CLI changes, update the bundled skill and its `last_modified` metadata in the same change. Keep profile data, access credentials and local deployment configuration outside Git and the Docker build context.

Codes such as `S06` refer to entries in `dashboard/glossary/site/entries.js`; `dashboard/glossary/captures.mjs` names their source. In the same commit as an interface change, run `just dashboard glossary CODE...` for the changed parts, look at the new pictures and correct the text. Give a new part an entry and a capture. For a removed part, delete its entry, capture and media, and add its code to `retired`. Never renumber or reuse a code. The captures use the made-up sessions in `dashboard/glossary/demo.mjs`; never photograph a real session.
