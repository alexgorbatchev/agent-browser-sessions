import type { Meta, StoryObj } from "storybook-react-rsbuild";
import { expect, within } from "storybook/test";
import { SessionStatus } from "../SessionStatus";
import { factory_client, fixture_state, fixture_private } from "./fixtures";

const meta: Meta<typeof SessionStatus> = {
  title: "browser-sessions/components/SessionStatus",
  component: SessionStatus,
  args: { client: factory_client(), state: fixture_state },
};
export default meta;
type Story = StoryObj<typeof SessionStatus>;

export const Editable: Story = {
  play: async ({ canvas, canvasElement, userEvent }) => {
    await expect(canvas.getByText("Active (every 15m)")).toBeVisible();
    await userEvent.click(canvas.getByRole("button", { name: "Edit session" }));
    const screen = within(canvasElement.ownerDocument.body);
    const form = within(await screen.findByRole("dialog", { name: "Edit session" }));
    await expect(form.getByLabelText("Account name")).toHaveValue("Book orders");
    await userEvent.click(form.getByRole("button", { name: "Cancel" }));
  },
};
export const Controlled: Story = {
  args: { state: { ...fixture_state, view: { ...fixture_state.view, id: fixture_private.id } } },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("button", { name: "Edit session" })).toBeDisabled();
    await expect(canvas.getByRole("button", { name: "Archive" })).toBeDisabled();
    await expect(canvas.getByText("Release control before changing this session.")).toBeVisible();
  },
};
