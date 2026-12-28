import type { Meta, StoryObj } from "storybook-react-rsbuild";
import { expect, fn } from "storybook/test";
import { MobileViewer } from "../MobileViewer";
import { fixture_stream } from "./fixtures";

const meta: Meta<typeof MobileViewer> = {
  title: "browser-sessions/components/MobileViewer",
  component: MobileViewer,
  args: { id: "books", connect: fixture_stream, fullscreen: false, onFullscreen: fn(), report: fn() },
};
export default meta;
type Story = StoryObj<typeof MobileViewer>;

export const Navigation: Story = {
  play: async ({ canvas, userEvent }) => {
    await expect(canvas.getByText("orders.example.com/account")).toBeVisible();
    await userEvent.click(canvas.getByRole("button", { name: "Back" }));
    await expect(canvas.getByRole("button", { name: "Forward" })).toBeEnabled();
    await expect(canvas.getByText("orders.example.com")).toBeVisible();
  },
};
export const Keyboard: Story = {
  play: async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Next field" }));
    const field = canvas.getByLabelText("Type into remote page");
    await expect(field).toHaveAttribute("type", "email");
    await userEvent.type(field, "a@example.com");
    await userEvent.click(canvas.getByRole("button", { name: "Send Enter" }));
    await expect(field).toHaveValue("");
  },
};
