import { Button, Input, Sheet, SheetContent, SheetTitle, Stack, Text } from "@alexgorbatchev/shadcn";
import {
  ArrowLeft,
  ArrowRight,
  Check,
  ChevronDown,
  ChevronUp,
  CornerDownLeft,
  Delete,
  Keyboard,
  Maximize,
  Minimize,
  RotateCw,
  X,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { changeText, connectMobile, shortUrl } from "../mobile";
import type { ConnectMobile, IField, IMeta, ISelection, SendInput } from "../mobile";

type InputKey = "Tab" | "Enter" | "Backspace";
interface IMobileProps {
  id: string;
  fullscreen: boolean;
  onFullscreen: (fullscreen: boolean) => void;
  report: (error: unknown) => void;
  connect?: ConnectMobile;
}
export function MobileViewer({ id, fullscreen, onFullscreen, report, connect = connectMobile }: IMobileProps) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const transmit = useRef<SendInput>(null);
  const [meta, setMeta] = useState<IMeta>();
  const [disconnected, setDisconnected] = useState(false);
  const [field, setField] = useState<IField>();
  const [selection, setSelection] = useState<ISelection>();
  const [chosen, setChosen] = useState<number[]>([]);
  const [tabsOpen, setTabsOpen] = useState(false);
  const [keyboard, setKeyboard] = useState(false);
  const [text, setText] = useState("");
  const send: SendInput = (command) => transmit.current?.(command);
  useEffect(() => {
    if (!canvas.current) return;
    const stream = connect({
      id,
      canvas: canvas.current,
      disconnected: () => setDisconnected(true),
      clearInput: () => setText(""),
      receive: (message) => {
        if (message.type === "meta") setMeta(message);
        if (message.type === "error") report(new Error(message.message));
        if (message.type !== "focus") return;
        if (message.kind === "select") {
          setSelection(message);
          setChosen(message.options.filter((o) => o.selected).map((o) => o.index));
          return;
        }
        setText("");
        setField(message.kind === "none" ? undefined : message);
        setKeyboard(message.kind !== "none");
      },
    });
    transmit.current = stream.send;
    return () => {
      transmit.current = null;
      stream.close();
    };
  }, [connect, id, report]);
  useEffect(() => {
    const sync = () => {
      if (!document.fullscreenElement) onFullscreen(false);
    };
    document.addEventListener("fullscreenchange", sync);
    return () => {
      document.removeEventListener("fullscreenchange", sync);
      if (document.fullscreenElement) void document.exitFullscreen().catch(() => {});
    };
  }, [onFullscreen]);
  const toggleFullscreen = () => {
    setKeyboard(false);
    onFullscreen(!fullscreen);
    if (!fullscreen) void document.documentElement.requestFullscreen?.().catch(() => {});
    else if (document.fullscreenElement) void document.exitFullscreen().catch(() => {});
  };
  const key = (key: InputKey, shift?: boolean) => {
    setText(key === "Backspace" ? Array.from(text).slice(0, -1).join("") : "");
    send({ type: "key", key, shift });
  };
  const tabs = meta?.tabs ?? [];
  const placeholder = field
    ? (field.label || field.placeholder || (field.kind === "iframe" ? "Embedded field" : "Type here")) + "…"
    : "Type here…";
  return (
    <Stack data-testid="MobileViewer" grow>
      {fullscreen ? (
        <Stack direction="horizontal" justify="end">
          <Button
            variant="ghost"
            size="icon"
            aria-label="Toggle keyboard bar"
            onClick={() => {
              setKeyboard(!keyboard);
              if (!keyboard) requestAnimationFrame(() => input.current?.focus());
            }}
          >
            <Keyboard aria-hidden />
          </Button>
          <Button variant="ghost" size="icon" aria-label="Exit full screen" onClick={toggleFullscreen}>
            <Minimize aria-hidden />
          </Button>
        </Stack>
      ) : (
        <Stack
          id="mobile-bar"
          direction="horizontal"
          align="center"
          gap="control"
          aria-label="Mobile browser navigation"
          render={<nav />}
        >
          <Button
            variant="ghost"
            size="icon"
            aria-label="Back"
            disabled={!meta?.canBack}
            onClick={() => send({ type: "nav", action: "back" })}
          >
            <ArrowLeft aria-hidden />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            aria-label="Forward"
            disabled={!meta?.canForward}
            onClick={() => send({ type: "nav", action: "forward" })}
          >
            <ArrowRight aria-hidden />
          </Button>
          <Stack grow>
            <Text truncate size="xs" id="mobile-url" title={meta?.url}>
              {disconnected ? "Disconnected · Tap Reconnect" : meta ? shortUrl(meta.url) || "Loading…" : "Connecting…"}
            </Text>
          </Stack>
          <Button
            variant="ghost"
            size="icon"
            aria-label="Reload page"
            onClick={() => send({ type: "nav", action: "reload" })}
          >
            <RotateCw aria-hidden />
          </Button>
          {tabs.length > 1 && (
            <Button
              variant="outline"
              size="icon"
              id="mobile-tabs"
              aria-label="Switch tabs"
              onClick={() => setTabsOpen(true)}
            >
              {tabs.length}
            </Button>
          )}
          <Button variant="ghost" size="icon" aria-label="Enter full screen" onClick={toggleFullscreen}>
            <Maximize aria-hidden />
          </Button>
        </Stack>
      )}
      <Stack id="mobile-stage" grow>
        <Stack
          grow
          render={<canvas id="mobile-canvas" ref={canvas} aria-label="Interactive mobile browser viewport" />}
        />
      </Stack>
      {(!fullscreen || keyboard) && (
        <Stack
          direction="horizontal"
          align="center"
          id="mobile-input-bar"
          data-focused={Boolean(field)}
          render={
            <form
              aria-label="Mobile keyboard input"
              onSubmit={(event) => {
                event.preventDefault();
                key("Enter");
              }}
            />
          }
        >
          <Stack grow>
            <Input
              id="mobile-text-input"
              aria-label="Type into remote page"
              ref={input}
              enterKeyHint="send"
              placeholder={placeholder}
              autoComplete={field?.autocomplete || (field?.isPassword ? "current-password" : "off")}
              type={field?.inputType || "text"}
              inputMode={field?.inputMode}
              value={text}
              onChange={(event) => {
                changeText(send, text, event.target.value);
                setText(event.target.value);
              }}
              onKeyDown={(event) => {
                if (event.key === "Backspace" && !text) {
                  event.preventDefault();
                  key("Backspace");
                }
              }}
            />
          </Stack>
          <Button
            type="button"
            size="icon"
            variant="ghost"
            aria-label="Previous field"
            onClick={() => key("Tab", true)}
          >
            <ChevronUp aria-hidden />
          </Button>
          <Button type="button" size="icon" variant="ghost" aria-label="Next field" onClick={() => key("Tab", false)}>
            <ChevronDown aria-hidden />
          </Button>
          <Button type="button" size="icon" variant="ghost" aria-label="Backspace" onClick={() => key("Backspace")}>
            <Delete aria-hidden />
          </Button>
          <Button type="submit" size="icon" aria-label="Send Enter">
            <CornerDownLeft aria-hidden />
          </Button>
        </Stack>
      )}
      <Sheet open={tabsOpen} onOpenChange={setTabsOpen}>
        <SheetContent side="bottom" showCloseButton={false}>
          <Stack padding="panel" gap="panel">
            <Stack direction="horizontal" align="center" justify="between">
              <SheetTitle>Open tabs</SheetTitle>
              <Button id="mobile-tab-close-sheet" variant="outline" onClick={() => setTabsOpen(false)}>
                <X aria-hidden />
                Close
              </Button>
            </Stack>
            {tabs.map((tab) => {
              const title = tab.title || shortUrl(tab.url) || "Tab";
              return (
                <Stack key={tab.id} direction="horizontal" align="center" gap="control">
                  <Stack grow>
                    <Button
                      variant={tab.active ? "secondary" : "outline"}
                      align="start"
                      truncate
                      onClick={() => {
                        send({ type: "tab", action: "switch", id: tab.id });
                        setTabsOpen(false);
                      }}
                    >
                      {title}
                    </Button>
                    <Text size="xs" tone="muted" truncate>
                      {shortUrl(tab.url)}
                    </Text>
                  </Stack>
                  {!tab.primary && (
                    <Button
                      size="icon"
                      variant="ghost"
                      aria-label={"Close tab " + title}
                      onClick={() => send({ type: "tab", action: "close", id: tab.id })}
                    >
                      <X aria-hidden />
                    </Button>
                  )}
                </Stack>
              );
            })}
          </Stack>
        </SheetContent>
      </Sheet>
      {selection && (
        <Sheet
          open
          onOpenChange={(open) => {
            if (!open) setSelection(undefined);
          }}
        >
          <SheetContent id="mobile-select-sheet" side="bottom" showCloseButton={false}>
            <Stack gap="panel" padding="panel">
              <Stack direction="horizontal" align="center" justify="between">
                <SheetTitle>{selection.label || "Select an option"}</SheetTitle>
                <Button
                  id="mobile-select-done"
                  onClick={() => {
                    if (selection.multiple) send({ type: "select", indices: chosen });
                    setSelection(undefined);
                  }}
                >
                  <Check aria-hidden />
                  Done
                </Button>
              </Stack>
              <Stack
                role="listbox"
                aria-label={selection.label || "Select an option"}
                aria-multiselectable={selection.multiple}
                gap="control"
              >
                {selection.options.map((option, pos) => {
                  const selected = chosen.includes(option.index);
                  return (
                    <Stack key={option.index}>
                      {option.group && option.group !== selection.options[pos - 1]?.group && (
                        <Text size="sm" tone="muted">
                          {option.group}
                        </Text>
                      )}
                      <Button
                        role="option"
                        aria-selected={selected}
                        disabled={option.disabled}
                        variant="outline"
                        align="start"
                        onClick={() => {
                          if (selection.multiple)
                            setChosen(selected ? chosen.filter((i) => i !== option.index) : [...chosen, option.index]);
                          else {
                            send({ type: "select", indices: [option.index] });
                            setSelection(undefined);
                          }
                        }}
                      >
                        {option.label}
                        {selected && <Check aria-hidden />}
                      </Button>
                    </Stack>
                  );
                })}
              </Stack>
            </Stack>
          </SheetContent>
        </Sheet>
      )}
    </Stack>
  );
}
