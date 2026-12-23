import { useScrollViewport } from "@alexgorbatchev/shadcn";
import { useEffect } from "react";

interface IRemoteFrameProps {
  url: string;
  /** Draws the desktop at its own size, for the scroll area around it to pan. */
  isFullSize: boolean;
  /** Dragging moves the scroll area instead of reaching the desktop. */
  isPanning: boolean;
  /** Starts at the middle of the desktop instead of its left edge. */
  isCentered: boolean;
}

/** The remote browser's desktop. Render it inside a ScrollArea. */
export function RemoteFrame({ url, isFullSize, isPanning, isCentered }: IRemoteFrameProps) {
  const viewport = useScrollViewport();
  useEffect(() => {
    if (!isFullSize || !viewport) return;
    if (isCentered) viewport.scrollTo({ left: (viewport.scrollWidth - viewport.clientWidth) / 2 });
    if (isPanning) viewport.focus({ preventScroll: true });
  }, [isFullSize, isCentered, isPanning, viewport]);
  return (
    <iframe
      data-testid="RemoteFrame"
      id="desktop"
      src={url}
      title="Selkies remote browser"
      allow="clipboard-read; clipboard-write; fullscreen"
      width={isFullSize ? 1280 : "100%"}
      height={isFullSize ? 800 : "100%"}
      inert={isPanning}
    />
  );
}
