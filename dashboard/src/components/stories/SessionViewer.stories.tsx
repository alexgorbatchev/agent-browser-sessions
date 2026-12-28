import type { Meta, StoryObj } from "storybook-react-rsbuild";
import { expect } from "storybook/test";
import { SessionViewer } from "../SessionViewer";
import { factory_client, fixture_state, fixture_handoff } from "./fixtures";

const meta: Meta<typeof SessionViewer> = {
  title: "browser-sessions/components/SessionViewer",
  component: SessionViewer,
  args: { client: factory_client(), state: fixture_state },
};
export default meta;
type Story = StoryObj<typeof SessionViewer>;

export const Idle: Story = {
  play: async ({ canvas, userEvent }) => {
    await expect(canvas.getByRole("heading", { name: "No active browser" })).toBeVisible();
    await userEvent.click(canvas.getByRole("button", { name: "Status" }));
    await expect(canvas.getByRole("button", { name: "Edit session" })).toBeEnabled();
    await expect(canvas.getByRole("button", { name: "Take control" })).toBeEnabled();
  },
};
export const Opening: Story = {
  args: { state: { ...fixture_handoff, isChanging: true, attempt: { phase: "opening", isSlow: true } } },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("heading", { name: "Opening private browser…" })).toBeVisible();
    await expect(canvas.getByText("Still waiting for the browser service.")).toBeVisible();
    await expect(canvas.queryByRole("button", { name: "Open sign-in" })).not.toBeInTheDocument();
  },
};
export const Failed: Story = {
  args: {
    state: {
      ...fixture_handoff,
      attempt: {
        phase: "failed",
        title: "Couldn’t open the private browser",
        text: "The browser service returned an error (502).",
      },
    },
  },
  play: async ({ canvas, userEvent }) => {
    await expect(canvas.getByRole("alert")).toHaveTextContent("502");
    const retry = canvas.getByRole("button", { name: "Try again" });
    await userEvent.click(canvas.getByRole("button", { name: "Status" }));
    await expect(retry).toBeEnabled();
    await expect(canvas.queryByRole("button", { name: "Open sign-in" })).not.toBeInTheDocument();
  },
};
export const HandedBack: Story = {
  args: { state: { ...fixture_state, view: fixture_handoff.view } },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("heading", { name: "Sign-in verified" })).toBeVisible();
    await expect(canvas.getByRole("button", { name: "Take control" })).toBeEnabled();
  },
};
