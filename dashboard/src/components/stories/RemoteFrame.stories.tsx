import { ScrollArea, ScrollBar, Stack } from "@alexgorbatchev/shadcn";
import type { Meta, StoryObj } from "storybook-react-rsbuild";
import { expect, waitFor } from "storybook/test";
import { RemoteFrame } from "../RemoteFrame";

const meta: Meta<typeof RemoteFrame> = {
  title: "browser-sessions/components/RemoteFrame",
  component: RemoteFrame,
  args: { url: "about:blank", isFullSize: true, isPanning: true, isCentered: true },
  render: (args) => (
    <Stack height="viewport">
      <ScrollArea grow scrollbars={<ScrollBar orientation="horizontal" />}>
        <RemoteFrame {...args} />
      </ScrollArea>
    </Stack>
  ),
};
export default meta;
type Story = StoryObj<typeof RemoteFrame>;

function scrollerOf(frame: HTMLElement): HTMLElement {
  let node = frame.parentElement;
  while (node && getComputedStyle(node).overflowX !== "scroll" && node.scrollWidth <= node.clientWidth)
    node = node.parentElement;
  if (!node) throw new Error("The frame is not in a scroll area");
  return node;
}

export const PansFromTheMiddle: Story = {
  play: async ({ canvas }) => {
    const frame = canvas.getByTestId("RemoteFrame");
    const scroller = scrollerOf(frame);
    await waitFor(() => expect(scroller).toHaveFocus());
    await expect(Math.abs(scroller.scrollLeft - (scroller.scrollWidth - scroller.clientWidth) / 2)).toBeLessThan(2);
    await expect(frame).toHaveAttribute("inert");
  },
};
export const FitsTheArea: Story = {
  args: { isFullSize: false, isPanning: false },
  play: async ({ canvas }) => {
    await expect(canvas.getByTestId("RemoteFrame")).toHaveAttribute("width", "100%");
    await expect(canvas.getByTestId("RemoteFrame")).not.toHaveAttribute("inert");
  },
};
