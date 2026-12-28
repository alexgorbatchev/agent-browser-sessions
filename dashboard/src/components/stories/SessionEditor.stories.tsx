import type { Meta, StoryObj } from "storybook-react-rsbuild";
import { expect, fn, waitFor, within } from "storybook/test";
import { SessionEditor } from "../SessionEditor";
import { factory_client, fixture_idle } from "./fixtures";

const meta: Meta<typeof SessionEditor> = {
  title: "browser-sessions/components/SessionEditor",
  component: SessionEditor,
  args: { client: factory_client(), onClose: fn() },
};
export default meta;
type Story = StoryObj<typeof SessionEditor>;

export const New: Story = {
  play: async ({ args, canvasElement, userEvent }) => {
    const screen = within(canvasElement.ownerDocument.body);
    const form = within(await screen.findByRole("dialog", { name: "New session" }));
    const checks = form.getByRole("button", { name: "Scheduled checks" });
    await expect(checks).toHaveAttribute("aria-expanded", "false");
    await userEvent.click(checks);
    await expect(checks).toHaveAttribute("aria-expanded", "true");
    const interval = await form.findByLabelText("Interval in seconds");
    await userEvent.type(interval, "15");
    await expect(interval).toBeInvalid();
    await userEvent.click(form.getByRole("button", { name: "Cancel" }));
    await expect(args.onClose).toHaveBeenCalledOnce();
  },
};
export const Busy: Story = {
  args: {
    session: fixture_idle,
    client: factory_client(async () => Response.json({ error: "Session busy" }, { status: 409 })),
  },
  play: async ({ canvasElement, userEvent }) => {
    const screen = within(canvasElement.ownerDocument.body);
    const form = within(await screen.findByRole("dialog", { name: "Edit session" }));
    await expect(form.getByRole("button", { name: "Scheduled checks" })).toHaveAttribute("aria-expanded", "true");
    await expect(form.getByLabelText(/Session ID/)).toHaveAttribute("readonly");
    await userEvent.type(form.getByLabelText("Account name"), " updated");
    await userEvent.click(form.getByRole("button", { name: "Save changes" }));
    const alert = await form.findByRole("alert");
    await expect(alert).toHaveTextContent("Your changes were not saved. Session busy. Your entries are still here");
    // The whole message is in view, not below the fields that fill the scroll area.
    const viewport = alert.closest("[data-slot=scroll-area-viewport]");
    if (!viewport) throw new Error("The error is outside the dialog's scroll area");
    await waitFor(() =>
      expect(alert.getBoundingClientRect().bottom).toBeLessThanOrEqual(viewport.getBoundingClientRect().bottom + 1),
    );
    await expect(form.getByLabelText("Account name")).toHaveValue("Book orders updated");
  },
};
/** On a phone the fields fill the dialog, and the error lands below them. */
export const BusyOnAPhone: Story = {
  ...Busy,
  play: Busy.play,
  globals: { viewport: { value: "mobile1", isRotated: false } },
};
