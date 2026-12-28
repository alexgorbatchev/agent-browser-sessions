import type { Meta, StoryObj } from "storybook-react-rsbuild";
import { expect } from "storybook/test";
import { SessionCard } from "../SessionCard";
import { factory_client, fixture_idle, fixture_pending, fixture_private } from "./fixtures";

const meta: Meta<typeof SessionCard> = {
  title: "browser-sessions/components/SessionCard",
  component: SessionCard,
  args: { client: factory_client(), role: "operator", session: fixture_idle, canPreview: true },
};
export default meta;
type Story = StoryObj<typeof SessionCard>;

export const Idle: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("link", { name: /Book orders/ })).toHaveAttribute("href", "#/sessions/books");
    await expect(canvas.getByText("Checks 15m")).toBeVisible();
  },
};
export const Locked: Story = {
  args: { session: fixture_private },
  play: async ({ canvas }) => {
    await expect(canvas.getByText("Locked in private control")).toBeVisible();
    await expect(canvas.queryByRole("img", { hidden: true })).not.toBeInTheDocument();
  },
};
export const Restricted: Story = {
  args: { role: "agent", session: fixture_pending },
  play: async ({ canvas }) => {
    await expect(canvas.getByText(/Preview hidden/)).toBeVisible();
    await expect(canvas.getByText("Needs sign-in")).toBeVisible();
  },
};
