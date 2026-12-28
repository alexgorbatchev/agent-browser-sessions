import { DensityProvider, ThemeProvider } from "@alexgorbatchev/shadcn";
import type { Preview } from "storybook-react-rsbuild";
import "@alexgorbatchev/shadcn/fonts.css";
import "../src/styles.css";

const preview: Preview = {
  parameters: { layout: "fullscreen" },
  decorators: [
    (Story) => (
      <ThemeProvider forcedTheme="dark">
        <DensityProvider density="desktop" touchOnMobile>
          <Story />
        </DensityProvider>
      </ThemeProvider>
    ),
  ],
};
export default preview;
