import type { Listener } from "./types";
import type { SendInput } from "./mobile";

interface IGesture {
  startX: number;
  startY: number;
  lastX: number;
  lastY: number;
  startTime: number;
  lastTime: number;
  vx: number;
  vy: number;
  scrolling: boolean;
}

export function listenForGestures(mobileCanvas: HTMLCanvasElement, sendMobile: SendInput, clearInput: Listener) {
  const controller = new AbortController();
  const { signal } = controller;
  let mobileGesture: IGesture | null = null;
  let mobileScrollRaf = 0;
  const mobilePendingScroll = { x: 0, y: 0, dx: 0, dy: 0 };
  let mobileMomentumRaf = 0;
  let mobileLastTouchEnd = 0;
  function stopMobileScrollLoops() {
    cancelAnimationFrame(mobileScrollRaf);
    cancelAnimationFrame(mobileMomentumRaf);
    mobileScrollRaf = 0;
    mobileMomentumRaf = 0;
  }

  function canvasPoint(clientX: number, clientY: number) {
    const rect = mobileCanvas.getBoundingClientRect();
    return {
      x: Math.max(0, Math.min(rect.width, clientX - rect.left)),
      y: Math.max(0, Math.min(rect.height, clientY - rect.top)),
    };
  }

  function flushMobileScroll() {
    mobileScrollRaf = 0;
    const { x, y, dx, dy } = mobilePendingScroll;
    mobilePendingScroll.dx = 0;
    mobilePendingScroll.dy = 0;
    if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) {
      sendMobile({ type: "scroll", x: Math.round(x), y: Math.round(y), dx: Math.round(dx), dy: Math.round(dy) });
    }
  }

  function queueMobileScroll(x: number, y: number, dx: number, dy: number) {
    mobilePendingScroll.x = x;
    mobilePendingScroll.y = y;
    mobilePendingScroll.dx += dx;
    mobilePendingScroll.dy += dy;
    if (!mobileScrollRaf) mobileScrollRaf = requestAnimationFrame(flushMobileScroll);
  }

  function startMobileMomentum(x: number, y: number, vx: number, vy: number) {
    let dx = vx * 16;
    let dy = vy * 16;
    const step = () => {
      dx *= 0.9;
      dy *= 0.9;
      if (Math.abs(dx) < 1 && Math.abs(dy) < 1) {
        mobileMomentumRaf = 0;
        return;
      }
      sendMobile({ type: "scroll", x: Math.round(x), y: Math.round(y), dx: Math.round(dx), dy: Math.round(dy) });
      mobileMomentumRaf = requestAnimationFrame(step);
    };
    if (Math.abs(dx) >= 2 || Math.abs(dy) >= 2) mobileMomentumRaf = requestAnimationFrame(step);
  }

  function sendTapAt(x: number, y: number) {
    clearInput();
    sendMobile({ type: "tap", x: Math.round(x), y: Math.round(y) });
  }

  mobileCanvas.addEventListener(
    "touchstart",
    (event) => {
      if (event.touches.length !== 1) {
        mobileGesture = null;
        return;
      }
      stopMobileScrollLoops();
      const touch = event.touches[0];
      const pt = canvasPoint(touch.clientX, touch.clientY);
      mobileGesture = {
        startX: pt.x,
        startY: pt.y,
        lastX: pt.x,
        lastY: pt.y,
        startTime: event.timeStamp,
        lastTime: event.timeStamp,
        vx: 0,
        vy: 0,
        scrolling: false,
      };
    },
    { signal, passive: true },
  );
  mobileCanvas.addEventListener(
    "touchmove",
    (event) => {
      if (!mobileGesture || event.touches.length !== 1) return;
      const touch = event.touches[0];
      const pt = canvasPoint(touch.clientX, touch.clientY);
      const totalDist = Math.hypot(pt.x - mobileGesture.startX, pt.y - mobileGesture.startY);
      if (!mobileGesture.scrolling && totalDist >= 8) mobileGesture.scrolling = true;
      if (!mobileGesture.scrolling) return;
      event.preventDefault();
      const dx = mobileGesture.lastX - pt.x;
      const dy = mobileGesture.lastY - pt.y;
      const dt = Math.max(4, event.timeStamp - mobileGesture.lastTime);
      mobileGesture.vx = mobileGesture.vx * 0.4 + (dx / dt) * 0.6;
      mobileGesture.vy = mobileGesture.vy * 0.4 + (dy / dt) * 0.6;
      mobileGesture.lastX = pt.x;
      mobileGesture.lastY = pt.y;
      mobileGesture.lastTime = event.timeStamp;
      queueMobileScroll(mobileGesture.startX, mobileGesture.startY, dx, dy);
    },
    { signal, passive: false },
  );
  mobileCanvas.addEventListener(
    "touchend",
    (event) => {
      if (!mobileGesture) return;
      const g = mobileGesture;
      mobileGesture = null;
      mobileLastTouchEnd = Date.now();
      if (g.scrolling) {
        if (mobileScrollRaf) {
          cancelAnimationFrame(mobileScrollRaf);
          flushMobileScroll();
        }
        startMobileMomentum(g.startX, g.startY, g.vx, g.vy);
      } else if (event.timeStamp - g.startTime < 500) {
        event.preventDefault();
        sendTapAt(g.lastX, g.lastY);
      }
    },
    { signal, passive: false },
  );
  mobileCanvas.addEventListener(
    "touchcancel",
    () => {
      mobileGesture = null;
    },
    { signal },
  );
  mobileCanvas.addEventListener(
    "click",
    (event) => {
      if (Date.now() - mobileLastTouchEnd < 400) return;
      const pt = canvasPoint(event.clientX, event.clientY);
      sendTapAt(pt.x, pt.y);
    },
    { signal },
  );
  mobileCanvas.addEventListener(
    "wheel",
    (event) => {
      event.preventDefault();
      const pt = canvasPoint(event.clientX, event.clientY);
      sendMobile({
        type: "scroll",
        x: Math.round(pt.x),
        y: Math.round(pt.y),
        dx: Math.round(event.deltaX),
        dy: Math.round(event.deltaY),
      });
    },
    { signal, passive: false },
  );

  return () => {
    controller.abort();
    stopMobileScrollLoops();
  };
}
