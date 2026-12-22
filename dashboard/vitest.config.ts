import { storybookTest } from "@storybook/addon-vitest/vitest-plugin";
import tailwind from "@tailwindcss/vite";
import { playwright } from "@vitest/browser-playwright";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [tailwind(), storybookTest({ configDir: ".storybook" })],
  optimizeDeps: { include: ["@alexgorbatchev/shadcn/image-viewer"] },
  test: {
    name: "dashboard",
    browser: { enabled: true, provider: playwright(), headless: true, instances: [{ browser: "chromium" }] },
  },
});
