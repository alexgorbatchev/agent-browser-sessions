import { spawn } from "node:child_process";

function allocatePort(): number {
  const reservation = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response() });
  const port = reservation.port;
  if (port === undefined) throw new Error("Failed to allocate port");
  void reservation.stop(true);
  return port;
}

type ExitCodeReader = () => number | null;

async function waitForIndex(url: string, exited: ExitCodeReader): Promise<void> {
  const deadline = Date.now() + 120_000;
  while (Date.now() < deadline) {
    const exitCode = exited();
    if (exitCode !== null) throw new Error(`Storybook exited before becoming ready (code ${exitCode})`);
    try {
      const response = await fetch(`${url}/index.json`);
      if (response.ok) return;
    } catch {
      // Server still starting.
    }
    await Bun.sleep(250);
  }
  throw new Error(`Timed out waiting for Storybook at ${url}`);
}

const port = allocatePort();
const url = `http://127.0.0.1:${port}`;
let serverExitCode: number | null = null;
const server = spawn(
  "bun",
  ["--bun", "run", "storybook", "dev", "--ci", "--host", "127.0.0.1", "--port", String(port), "--exact-port"],
  { detached: true, stdio: "inherit" },
);
server.on("exit", (code) => {
  serverExitCode = code ?? 1;
});

function stopServer(): void {
  if (server.pid === undefined || serverExitCode !== null) return;
  try {
    process.kill(-server.pid, "SIGTERM");
  } catch {
    // Process group already exited.
  }
}

try {
  await waitForIndex(url, () => serverExitCode);
  const runner = Bun.spawn(["bun", "run", "test-storybook", "--url", url, "--index-json", ...Bun.argv.slice(2)], {
    stdio: ["inherit", "inherit", "inherit"],
  });
  process.exitCode = await runner.exited;
} finally {
  stopServer();
}
