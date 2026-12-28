import type { Meta, StoryObj } from "storybook-react-rsbuild";
import { expect } from "storybook/test";
import { Dashboard } from "../Dashboard";
import { factory_client } from "./fixtures";

const meta: Meta<typeof Dashboard> = {
  title: "browser-sessions/components/Dashboard",
  component: Dashboard,
  args: { client: factory_client() },
};
export default meta;
type Story = StoryObj<typeof Dashboard>;

export const Gateway: Story = {
  play: async ({ canvas, userEvent }) => {
    const filter = await canvas.findByRole("searchbox");
    await userEvent.type(filter, "payroll");
    await expect(canvas.getByRole("link", { name: /Payroll/ })).toBeVisible();
    await expect(canvas.queryByRole("heading", { name: "Book orders" })).not.toBeInTheDocument();
    await userEvent.clear(filter);
    await expect(canvas.getByRole("heading", { name: "Book orders" })).toBeVisible();
  },
};
export const Token: Story = {
  args: {
    client: factory_client(async (path) =>
      path.startsWith("/sign-in/")
        ? new Response(null, { status: 404 })
        : Response.json({ error: "Invalid access token." }, { status: 401 }),
    ),
  },
  play: async ({ canvas, userEvent }) => {
    const token = await canvas.findByLabelText("Browser sessions access token");
    await userEvent.type(token, "test-token");
    await userEvent.click(canvas.getByRole("button", { name: "Connect" }));
    await expect(await canvas.findByRole("alert")).toHaveTextContent("Invalid access token.");
    await expect(canvas.getByLabelText("Browser sessions access token")).toHaveValue("");
  },
};
