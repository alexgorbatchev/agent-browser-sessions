import tailwind from "bun-plugin-tailwind";

const coverage = process.argv.includes("--coverage");
const output = process.env.DASHBOARD_OUT ?? "../web";
if (coverage && !process.env.DASHBOARD_OUT) throw new Error("Coverage requires a separate DASHBOARD_OUT directory");
const result = await Bun.build({
  entrypoints: ["src/main.tsx"],
  target: "browser",
  reactCompiler: true,
  plugins: [tailwind],
  define: { "process.env.NODE_ENV": JSON.stringify("production") },
  naming: "dashboard.[ext]",
  minify: !coverage,
  sourcemap: coverage ? "external" : "none",
});
if (!result.success) throw new AggregateError(result.logs, "Dashboard build failed");
for (const artifact of result.outputs) {
  await Bun.write(output + "/" + artifact.path, artifact);
}

// Keep fonts on the dashboard origin. The broker disallows data URLs.
const fonts = "node_modules/@fontsource-variable/jetbrains-mono/";
for (const file of ["index.css", "LICENSE", ...new Bun.Glob("files/*-wght-normal.woff2").scanSync({ cwd: fonts })]) {
  await Bun.write(output + "/fonts/" + file, Bun.file(fonts + file));
}
