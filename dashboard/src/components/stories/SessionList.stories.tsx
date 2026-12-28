import type { Meta, StoryObj } from "storybook-react-rsbuild";
import { expect, within, waitFor } from "storybook/test";
import { SessionList } from "../SessionList";
import { factory_client, fixture_state } from "./fixtures";

const meta: Meta<typeof SessionList> = {
  title: "browser-sessions/components/SessionList",
  component: SessionList,
  args: { client: factory_client(), state: fixture_state },
};
export default meta;
type Story = StoryObj<typeof SessionList>;

export const Loading: Story = {
  args: { state: { ...fixture_state, hasLoaded: false, sessions: [] } },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("status")).toHaveTextContent("Loading sessions…");
    await expect(canvas.queryByText("No sessions connected.")).not.toBeInTheDocument();
    await expect(canvas.queryByText("0 sessions")).not.toBeInTheDocument();
  },
};

export const Unavailable: Story = {
  args: { state: { ...fixture_state, hasLoaded: false, sessions: [], listError: "Retrying automatically…" } },
  play: async ({ canvas }) => {
    const alert = canvas.getByRole("alert");
    await expect(alert).toHaveTextContent("Couldn’t load sessions");
    await expect(alert).toHaveTextContent("Retrying automatically…");
    await expect(canvas.queryByText("Loading sessions…")).not.toBeInTheDocument();
    await expect(canvas.queryByText("No sessions connected.")).not.toBeInTheDocument();
  },
};

export const Empty: Story = {
  args: { state: { ...fixture_state, sessions: [] } },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("status")).toHaveTextContent("No sessions connected.");
    await expect(canvas.queryByText("Loading sessions…")).not.toBeInTheDocument();
  },
};

export const Overview: Story = {
  play: async ({ canvas, userEvent, canvasElement }) => {
    await expect(canvas.getByRole("link", { name: "Archive (1)" })).toHaveAttribute("href", "#/archive");
    await userEvent.click(canvas.getByRole("button", { name: "New session" }));
    const screen = within(canvasElement.ownerDocument.body);
    const dialog = within(await screen.findByRole("dialog", { name: "New session" }));
    await userEvent.click(dialog.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  },
};
export const Archive: Story = {
  args: { state: { ...fixture_state, view: { ...fixture_state.view, isArchive: true } } },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("link", { name: /Projects/ })).toHaveAttribute("href", "#/sessions/projects");
    await expect(canvas.queryByRole("button", { name: "New session" })).not.toBeInTheDocument();
  },
};
export const NoResults: Story = {
  args: { state: { ...fixture_state, filter: "missing" } },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("status")).toHaveTextContent("No matching sessions.");
    await expect(canvas.queryByTestId("SessionCard")).not.toBeInTheDocument();
  },
};
