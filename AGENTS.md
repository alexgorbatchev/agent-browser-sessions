# Development

Run `just check` for formatting, lint and workspace tests. Run the dashboard tests from `tests/dashboard` with `npm ci`, `npx playwright install chromium` and `npm test`. Use `just build` for release binaries and Docker Compose for a packaged browser smoke test.

The Linux service uses Xvfb and xauth for per-profile displays. Private control starts Selkies on a lease-owned Unix socket. Verify changes to the viewer against the packaged service.

Keep service actions and authentication rules consistent across the server, CLI and dashboard. When the CLI changes, update the bundled skill and its `last_modified` metadata in the same change. Keep profile data, access credentials and local deployment configuration outside Git and the Docker build context.
