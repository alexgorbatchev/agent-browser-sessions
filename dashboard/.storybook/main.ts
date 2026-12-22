import type { StorybookConfig } from "@storybook/react-vite";
import tailwind from "@tailwindcss/vite";

const config: StorybookConfig = {
  framework: "@storybook/react-vite",
  stories: ["../src/components/stories/*.stories.tsx"],
  addons: ["@storybook/addon-vitest"],
  core: { disableTelemetry: true },
  viteFinal(config) {
    return { ...config, plugins: [...(config.plugins ?? []), tailwind()] };
  },
};
export default config;
