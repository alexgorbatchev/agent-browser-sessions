import { ThemeProvider } from "@alexgorbatchev/shadcn";
import type { Meta, StoryObj } from "storybook-react-rsbuild";
import { expect, waitFor, within } from "storybook/test";
import { ThemeMenu } from "../ThemeMenu";

const meta: Meta<typeof ThemeMenu> = {
  title: "browser-sessions/components/ThemeMenu",
  component: ThemeMenu,
  decorators: [
    (Story) => (
      <ThemeProvider storageKey="theme-menu-story">
        <Story />
      </ThemeProvider>
    ),
  ],
};
export default meta;
type Story = StoryObj<typeof ThemeMenu>;

const Default: Story = {
  play: async ({ canvas, canvasElement, userEvent }) => {
    const { body } = canvasElement.ownerDocument;
    const screen = within(body);
    for (const name of ["Light", "Dark", "System"]) {
      await userEvent.click(canvas.getByRole("button", { name: "Theme" }));
      await userEvent.click(await screen.findByRole("menuitemradio", { name }));
      await waitFor(() => expect(screen.queryByRole("menu")).not.toBeInTheDocument());
      await userEvent.click(canvas.getByRole("button", { name: "Theme" }));
      await expect(await screen.findByRole("menuitemradio", { name })).toBeChecked();
      await userEvent.keyboard("{Escape}");
      await waitFor(() => expect(screen.queryByRole("menu")).not.toBeInTheDocument());
    }
  },
};
export { Default as ThemeMenu };
