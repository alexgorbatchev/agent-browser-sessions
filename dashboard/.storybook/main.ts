import { pluginReact } from "@rsbuild/plugin-react";
import tailwind from "@tailwindcss/postcss";
import type { StorybookConfig } from "storybook-react-rsbuild";

const config: StorybookConfig = {
  framework: "storybook-react-rsbuild",
  stories: ["../src/components/stories/*.stories.tsx"],
  core: { disableTelemetry: true },
  rsbuildFinal(rsbuildConfig) {
    return {
      ...rsbuildConfig,
      plugins: [...(rsbuildConfig.plugins ?? []), pluginReact()],
      tools: {
        ...rsbuildConfig.tools,
        postcss: {
          postcssOptions: {
            plugins: [tailwind()],
          },
        },
      },
    };
  },
};
export default config;
