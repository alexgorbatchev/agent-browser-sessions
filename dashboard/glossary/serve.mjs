// Serves the built dashboard the way the broker does, without the broker. demo.mjs answers its requests.
import { createReadStream, existsSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const page = fileURLToPath(new URL("../../web/index.html", import.meta.url));
const built = resolve(process.env.DASHBOARD_OUT ?? fileURLToPath(new URL("../../web", import.meta.url)));
const types = { ".css": "text/css", ".js": "text/javascript", ".woff2": "font/woff2" };

if (!existsSync(join(built, "dashboard.js"))) {
  console.error("The dashboard is not built. Run `just dashboard glossary`, which builds it first.");
  process.exit(1);
}

createServer((request, response) => {
  const path = new URL(request.url, "http://localhost").pathname;
  if (path === "/" || path.startsWith("/sign-in/")) {
    response.setHeader("Content-Type", "text/html");
    response.setHeader(
      "Content-Security-Policy",
      "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' blob:; connect-src 'self'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'",
    );
    createReadStream(page).pipe(response);
    return;
  }
  const file = join(built, path);
  if (!/^\/(dashboard\.(css|js)|fonts\/[\w/.-]+)$/.test(path) || !existsSync(file)) {
    response.writeHead(404).end();
    return;
  }
  response.setHeader("Content-Type", types[extname(path)] ?? "application/octet-stream");
  createReadStream(file).pipe(response);
}).listen(Number(process.argv[2]), "127.0.0.1");
