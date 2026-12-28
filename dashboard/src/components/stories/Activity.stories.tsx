import type { Meta, StoryObj } from "storybook-react-rsbuild";
import { expect, within } from "storybook/test";
import { Activity } from "../Activity";
import { factory_client } from "./fixtures";

const meta: Meta<typeof Activity> = {
  title: "browser-sessions/components/Activity",
  component: Activity,
  args: { client: factory_client() },
};
export default meta;
type Story = StoryObj<typeof Activity>;

export const Audit: Story = {
  play: async ({ canvas, userEvent, canvasElement }) => {
    await expect(await canvas.findByText("Read session status")).toBeVisible();
    await userEvent.click(canvas.getByRole("combobox", { name: "Show" }));
    const screen = within(canvasElement.ownerDocument.body);
    await userEvent.click(await screen.findByRole("option", { name: "Access history" }));
    await expect(canvas.getByRole("combobox", { name: "Show" })).toHaveTextContent("Access history");
    await expect(await canvas.findByText(/2 requests/)).toBeVisible();
  },
};
export const Unavailable: Story = {
  args: { client: factory_client(async () => Response.json({ error: "Audit unavailable" }, { status: 503 })) },
  play: async ({ canvas, userEvent }) => {
    await expect(await canvas.findByRole("alert")).toHaveTextContent("Audit unavailable");
    await userEvent.click(canvas.getByRole("button", { name: "Refresh" }));
    await expect(await canvas.findByRole("alert")).toHaveTextContent("Audit unavailable");
  },
};
