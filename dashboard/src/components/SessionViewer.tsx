import {
  Badge,
  Button,
  ButtonLink,
  Container,
  Heading,
  ScrollArea,
  ScrollBar,
  Separator,
  Spinner,
  Stack,
  Text,
} from "@alexgorbatchev/shadcn";
import { Activity, ArrowLeft, Check, Info, LogOut, Monitor, PanelsTopLeft, Plug, Smartphone } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useMediaQuery } from "usehooks-ts";
import { canWatch, signInStateText, siteHost, stopped } from "../format";
import { describe } from "../presentation";
import { MobileViewer } from "./MobileViewer";
import { SessionStatus } from "./SessionStatus";
import type { IPageProps } from "./types";

export function SessionViewer({ client, state }: IPageProps) {
  const {
    view: { id, isHandoff },
    isGateway,
    isChanging,
    role,
    isReconnecting,
    viewerKey,
    hasControl,
    expired,
  } = state;
  const session = state.sessions.find((s) => s.id === id);
  const narrow = useMediaQuery("(max-width: 42rem)");
  const iconOnly = useMediaQuery("(max-width: 66rem)");
  const [showStatus, setShowStatus] = useState(false);
  const [fit, setFit] = useState(!isHandoff);
  const [pan, setPan] = useState(false);
  const [phone, setPhone] = useState(narrow);
  const [fullscreen, setFullscreen] = useState(false);
  const frame = useRef<HTMLIFrameElement>(null);
  const display = describe(state, session);
  const live = !display.title;
  const mobile = live && hasControl && phone;
  const url =
    live && !mobile ? (hasControl ? "/desktop/" + encodeURIComponent(id ?? "") + "/" : state.watch?.url) : undefined;
  const fullSize = Boolean(url) && narrow && !fit;
  const panning = fullSize && (!hasControl || pan);
  const name = session?.label ?? id;
  const info = isHandoff
    ? siteHost(session)
    : session?.controller
      ? "Controller: " + session.controller
      : signInStateText(session);
  const action = role === "operator" ? display.action : undefined;
  const inHeader = live || (!isHandoff && (showStatus || display.busy));
  const compact = narrow && mobile;
  const managing = !isHandoff && role === "operator" && session && stopped(session.status);
  useEffect(() => {
    if (!fullSize) return;
    const viewport = frame.current?.closest<HTMLElement>('[data-slot="scroll-area-viewport"]');
    if (!viewport) return;
    if (!isHandoff) viewport.scrollLeft = (viewport.scrollWidth - viewport.clientWidth) / 2;
    if (panning) viewport.focus({ preventScroll: true });
  }, [fullSize, isHandoff, panning]);
  const activity = session && !isHandoff && (
    <ButtonLink
      id="session-activity"
      variant="ghost"
      size={iconOnly && !compact ? "icon" : "default"}
      href={"#/sessions/" + encodeURIComponent(session.id) + "/activity"}
      aria-label="Activity"
      title="Activity"
    >
      <Activity size={16} aria-hidden />
      {(!iconOnly || compact) && "Activity"}
    </ButtonLink>
  );
  const disconnect = !isGateway && (
    <Button
      id="detail-sign-out"
      size={compact ? "default" : "icon"}
      variant="ghost"
      onClick={client.disconnect}
      aria-label="Disconnect"
      title="Disconnect"
    >
      <LogOut size={16} aria-hidden />
      {compact && "Disconnect"}
    </Button>
  );
  const control = action && (
    <Button
      id="control"
      onClick={client.control}
      disabled={isChanging}
      fullWidth={narrow && inHeader && !live}
      aria-label={action}
      title={
        !hasControl && session?.status === "active" ? "End the current agent lease and enter private control" : action
      }
    >
      {isChanging ? <Spinner /> : !compact && hasControl && <Check size={16} aria-hidden />}
      {compact ? "Done" : action}
    </Button>
  );
  return (
    <Stack data-testid="SessionViewer" id="detail" render={<main />} grow>
      {!fullscreen && (
        <>
          <Stack
            id="viewer-toolbar"
            render={<header />}
            direction="horizontal"
            align="center"
            gap="control"
            padding={narrow ? "none" : "panel-sm"}
          >
            <ButtonLink
              variant="ghost"
              href={isHandoff ? "/" : "#/"}
              aria-label="All sessions"
              size={iconOnly ? "icon" : "default"}
              onClick={(event) => {
                if (isHandoff) {
                  event.preventDefault();
                  void client.leaveHandoff();
                }
              }}
            >
              {mobile ? <PanelsTopLeft aria-hidden size={16} /> : <ArrowLeft aria-hidden size={16} />}
              {!iconOnly && "Sessions"}
            </ButtonLink>
            <Stack grow direction="horizontal" align="center" gap="control">
              <Stack grow>
                <Heading level={1} id="name" size={iconOnly ? "sm" : "base"} title={name} truncate>
                  {name}
                </Heading>
              </Stack>
              {(!narrow || (isHandoff && !mobile)) && (
                <Badge role="status" id="mode" variant={display.variant ?? "secondary"}>
                  {display.mode}
                </Badge>
              )}
              {!iconOnly && session && info && (!hasControl || isHandoff) ? (
                <Text tone="muted" size="sm" truncate id="details" title={info}>
                  {info}
                </Text>
              ) : null}
            </Stack>
            <Stack direction="horizontal" align="center" gap={narrow ? "none" : "control"} id="viewer-actions">
              <Button
                id="status-toggle"
                variant={showStatus ? "secondary" : "ghost"}
                size={iconOnly && (live || isHandoff) ? "icon" : "default"}
                aria-label="Status"
                title="Status"
                disabled={!session}
                aria-expanded={showStatus}
                aria-controls="status-panel"
                onClick={() => setShowStatus(!showStatus)}
              >
                <Info size={16} aria-hidden />
                {(!iconOnly || (!live && !isHandoff)) && <span>Status</span>}
              </Button>
              {!compact && activity}
              {live && (
                <Button
                  variant="ghost"
                  size={iconOnly ? "icon" : "default"}
                  disabled={isChanging || isReconnecting}
                  onClick={client.reconnect}
                  aria-label="Reconnect"
                  title="Reconnect"
                >
                  {isReconnecting ? <Spinner /> : <Plug size={16} aria-hidden />}
                  {!iconOnly && "Reconnect"}
                </Button>
              )}
              {hasControl && (narrow || mobile) && (
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label={mobile ? "Desktop" : "Mobile"}
                  title={mobile ? "Desktop" : "Mobile"}
                  onClick={() => {
                    setPhone(!phone);
                    setPan(false);
                  }}
                >
                  {mobile ? <Monitor size={16} aria-hidden /> : <Smartphone aria-hidden size={16} />}
                </Button>
              )}
              {inHeader && (!narrow || mobile) && control}
              {!compact && disconnect}
            </Stack>
          </Stack>
          {narrow && !mobile && (url || (inHeader && action)) && (
            <Stack direction="horizontal" wrap align="center" justify="between" padding="control" gap="control">
              {url && (
                <Button
                  variant="outline"
                  onClick={() => {
                    setFit(!fit);
                    setPan(false);
                  }}
                >
                  {fit ? "Full size" : "Fit"}
                </Button>
              )}
              {fullSize && hasControl && (
                <Button variant="outline" aria-pressed={pan} onClick={() => setPan(!pan)}>
                  {pan ? "Interact" : "Pan"}
                </Button>
              )}
              {inHeader && control}
            </Stack>
          )}
          <Separator />
          {showStatus && (
            <>
              <SessionStatus state={state} client={client} />
              {compact && !isHandoff && (
                <Stack direction="horizontal" wrap padding="control" gap="control">
                  {activity}
                  {disconnect}
                </Stack>
              )}
              <Separator />
            </>
          )}
        </>
      )}
      {mobile && id ? (
        <MobileViewer
          key={viewerKey}
          id={id}
          fullscreen={fullscreen}
          onFullscreen={setFullscreen}
          report={client.report}
        />
      ) : (
        <ScrollArea
          grow
          id="stage"
          scrollbars={
            <>
              <ScrollBar />
              <ScrollBar orientation="horizontal" />
            </>
          }
        >
          <iframe
            id="desktop"
            key={viewerKey}
            ref={frame}
            src={url}
            hidden={!url}
            title="Selkies remote browser"
            allow="clipboard-read; clipboard-write; fullscreen"
            width={fullSize ? 1280 : "100%"}
            height={fullSize ? 800 : "100%"}
            inert={panning}
          />
          {!live && (
            <Stack height="full" justify="center" align="center">
              <Container width="md" padding="panel">
                <Stack align="center" gap="panel" aria-busy={display.busy}>
                  {display.busy && <Spinner aria-label="Connecting" />}
                  <Text
                    render={<h2 />}
                    align="center"
                    size="lg"
                    weight="semibold"
                    id="stage-title"
                    tone={display.variant === "destructive" ? "destructive" : "default"}
                  >
                    {display.title}
                  </Text>
                  {display.message && (
                    <Text
                      id="stage-message"
                      role={display.variant === "destructive" ? "alert" : "status"}
                      align="center"
                    >
                      {display.message}
                    </Text>
                  )}
                  {display.meta && (!showStatus || managing) && (
                    <Text id="stage-meta" size="sm" align="center" tone="muted">
                      {display.meta}
                    </Text>
                  )}
                  <Stack id="stage-actions" direction="horizontal" gap="control" wrap justify="center">
                    {!inHeader && control}
                    {expired && !isHandoff && canWatch(session, role) && (
                      <Button variant="outline" onClick={client.resumeWatch}>
                        Watch live
                      </Button>
                    )}
                    {managing && !showStatus && (
                      <Button
                        disabled={isChanging || session.control_mode !== "none"}
                        onClick={() => client.change(session.status === "archived" ? "restore" : "resume")}
                      >
                        {session.status === "archived" ? "Restore session" : "Resume session"}
                      </Button>
                    )}
                  </Stack>
                </Stack>
              </Container>
            </Stack>
          )}
        </ScrollArea>
      )}
    </Stack>
  );
}
