import type { HTMLAttributes } from "react";
import { listenForGestures } from "./gestures";
import type { Listener } from "./types";

interface ITab {
  id: string;
  title?: string;
  url: string;
  primary: boolean;
  active: boolean;
}
interface IOption {
  index: number;
  label: string;
  disabled: boolean;
  selected: boolean;
  group?: string;
}
export interface IMeta {
  type: "meta";
  url: string;
  tabs: ITab[];
  canBack: boolean;
  canForward: boolean;
}
export interface ISelection {
  type: "focus";
  kind: "select";
  label: string;
  multiple: boolean;
  options: IOption[];
}
export interface IField {
  type: "focus";
  kind: "input" | "iframe";
  inputType?: string;
  inputMode?: HTMLAttributes<HTMLInputElement>["inputMode"];
  autocomplete?: string;
  isPassword?: boolean;
  label?: string;
  placeholder?: string;
}
type EventData = IMeta | ISelection | IField | { type: "focus"; kind: "none" } | { type: "error"; message: string };
type InputCommand =
  | { type: "tap"; x: number; y: number }
  | { type: "scroll"; x: number; y: number; dx: number; dy: number }
  | { type: "resize"; width: number; height: number; dpr: number }
  | { type: "key"; key: "Tab" | "Backspace" | "Enter"; shift?: boolean }
  | { type: "text"; text: string }
  | { type: "select"; indices: number[] }
  | { type: "tab"; action: "switch" | "close"; id: string }
  | { type: "nav"; action: "back" | "forward" | "reload" };
export type SendInput = (command: InputCommand) => void;
interface IConnection {
  send: SendInput;
  close: Listener;
}
interface IStream {
  id: string;
  canvas: HTMLCanvasElement;
  receive: (event: EventData) => void;
  disconnected: Listener;
  clearInput: Listener;
}
export type ConnectMobile = (stream: IStream) => IConnection;
export function shortUrl(raw: string) {
  try {
    const url = new URL(raw);
    return url.hostname + (url.pathname === "/" ? "" : url.pathname);
  } catch {
    return raw;
  }
}
export function changeText(send: SendInput, previous: string, value: string) {
  const old = Array.from(previous);
  const next = Array.from(value);
  let prefix = 0;
  while (prefix < Math.min(old.length, next.length) && old[prefix] === next[prefix]) prefix++;
  for (let i = prefix; i < old.length; i++) send({ type: "key", key: "Backspace" });
  if (prefix < next.length) send({ type: "text", text: next.slice(prefix).join("") });
}

// While the phone view is open, an extra history entry turns the device's Back into the remote page's Back.
// Once the view closes that entry means nothing, so the next Back passes straight through it.
let skipEntry: Listener | undefined;
function stopSkipping() {
  if (skipEntry) window.removeEventListener("popstate", skipEntry);
  skipEntry = undefined;
}
function skipNextBack() {
  const { href } = location;
  stopSkipping();
  skipEntry = () => {
    stopSkipping();
    if (location.href === href) history.back();
  };
  window.addEventListener("popstate", skipEntry);
}

export const connectMobile: ConnectMobile = ({ id, canvas, receive, disconnected, clearInput }) => {
  const protocol = location.protocol === "https:" ? "wss:" : "ws:";
  const socket = new WebSocket(protocol + "//" + location.host + "/desktop/" + encodeURIComponent(id) + "/mobile");
  const send: SendInput = (message) => {
    if (socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify(message));
  };
  const gestures = listenForGestures(canvas, send, clearInput);
  let sequence = 0;
  let canBack = false;
  let sentinel = Boolean(history.state?.mobileNav);
  stopSkipping();
  const back = () => {
    if (!sentinel) return;
    sentinel = false;
    if (canBack) send({ type: "nav", action: "back" });
  };
  window.addEventListener("popstate", back);
  const draw = async (blob: Blob) => {
    const version = ++sequence;
    const bitmap = await createImageBitmap(blob);
    try {
      if (version !== sequence) return;
      if (canvas.width !== bitmap.width) canvas.width = bitmap.width;
      if (canvas.height !== bitmap.height) canvas.height = bitmap.height;
      canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
    } finally {
      bitmap.close();
    }
  };
  let lastSize = "";
  let debounce: number | undefined;
  const resize = () => {
    if (socket.readyState !== WebSocket.OPEN) return;
    const width = Math.max(280, Math.min(1280, canvas.clientWidth));
    const height = Math.max(240, Math.min(800, canvas.clientHeight));
    const dpr = Math.min(2, Math.max(1, window.devicePixelRatio || 1));
    const size = width + "x" + height + "@" + dpr;
    if (size === lastSize) return;
    lastSize = size;
    send({ type: "resize", width, height, dpr });
  };
  const observer = new ResizeObserver(() => {
    window.clearTimeout(debounce);
    debounce = window.setTimeout(resize, 100);
  });
  observer.observe(canvas);
  socket.binaryType = "blob";
  socket.onopen = resize;
  socket.onmessage = (event) => {
    if (event.data instanceof Blob) {
      // A corrupt frame can be dropped. The next frame is independent.
      void draw(event.data).catch(() => {});
      return;
    }
    if (typeof event.data !== "string") return;
    let message: EventData;
    try {
      message = JSON.parse(event.data);
    } catch {
      return;
    }
    if (message?.type === "meta") {
      canBack = message.canBack;
      if (canBack && !sentinel) {
        history.pushState({ mobileNav: true }, "");
        sentinel = true;
      }
    }
    if (message) receive(message);
  };
  socket.onclose = disconnected;
  return {
    send,
    close: () => {
      sequence++;
      window.removeEventListener("popstate", back);
      if (history.state?.mobileNav) skipNextBack();
      window.clearTimeout(debounce);
      observer.disconnect();
      gestures();
      socket.onopen = socket.onmessage = socket.onclose = null;
      socket.close();
    },
  };
};
