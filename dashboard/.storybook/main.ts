import { defineStorybookConfig } from "@alexgorbatchev/bun-browser-test/storybook";

export default defineStorybookConfig({
  stories: ["../src/components/stories/*.stories.tsx"],
  core: { disableTelemetry: true },
});
