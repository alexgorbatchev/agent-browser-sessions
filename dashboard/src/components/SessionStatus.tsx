import { Button, Grid, Stack, Text } from "@alexgorbatchev/shadcn";
import { Archive, ArchiveRestore, Pause, Pencil, Play } from "lucide-react";
import { useState } from "react";
import {
  browserRunning,
  browserStateText,
  checkStateText,
  dateText,
  lastCheckText,
  signInStateText,
  siteHost,
} from "../format";
import type { ISession } from "../types";
import { SessionEditor } from "./SessionEditor";
import type { IPageProps } from "./types";

export function SessionStatus({ state, client }: IPageProps) {
  const [editing, setEditing] = useState<ISession>();
  const session = state.sessions.find((s) => s.id === state.view.id);
  const archived = session?.status === "archived";
  const paused = session?.status === "paused";
  const busy = state.hasControl || session?.control_mode !== "none";
  const disabled = state.isChanging || busy;
  const entries = [
    ["browser", "Browser", browserStateText(session)],
    ["signin", "Sign-in", signInStateText(session)],
    ["checks", "Checks", checkStateText(session)],
    ["last", "Last check", lastCheckText(session)],
    ["match", "Last selector match", session?.ready_selector && dateText(session.last_synced, true)],
    ["controller", "Controller", session?.controller],
    ["site", "Site", siteHost(session)],
  ];
  return (
    <Stack
      data-testid="SessionStatus"
      id="status-panel"
      aria-label="Broker session status"
      render={<section />}
      padding="panel"
      gap="panel"
    >
      <Grid columns={{ base: 2, sm: 3, lg: 4 }} render={<dl />}>
        {entries.map(
          ([key, term, value]) =>
            value && (
              <Stack key={key} gap="none">
                <Text render={<dt />} tone="muted" size="xs">
                  {term}
                </Text>
                <Text render={<dd />} id={"stat-" + key} size="sm">
                  {value}
                </Text>
              </Stack>
            ),
        )}
      </Grid>
      {session && !state.view.isHandoff && state.role === "operator" && (
        <Stack gap="panel-sm">
          <Stack direction="horizontal" wrap gap="control">
            {!archived && (
              <>
                <Button variant="outline" id="edit-session" disabled={disabled} onClick={() => setEditing(session)}>
                  <Pencil size={16} aria-hidden />
                  Edit session
                </Button>
                <Button
                  variant="outline"
                  id="pause-session"
                  disabled={disabled}
                  onClick={() => client.change(paused ? "resume" : "pause")}
                >
                  {paused ? <Play size={16} aria-hidden /> : <Pause size={16} aria-hidden />}
                  {paused ? "Resume" : "Pause"}
                </Button>
              </>
            )}
            <Button
              variant="outline"
              id="archive-session"
              disabled={disabled}
              onClick={() => client.change(archived ? "restore" : "archive")}
            >
              {archived ? <ArchiveRestore size={16} aria-hidden /> : <Archive size={16} aria-hidden />}
              {archived ? "Restore" : "Archive"}
            </Button>
          </Stack>
          {busy ? (
            <Text size="sm" tone="muted">
              Release control before changing this session.
            </Text>
          ) : (
            !paused &&
            !archived &&
            browserRunning(session) && (
              <Text tone="muted" size="sm">
                Pause and archive close the browser. Some sites may require sign-in again.
              </Text>
            )
          )}
        </Stack>
      )}
      {editing && <SessionEditor session={editing} client={client} onClose={() => setEditing(undefined)} />}
    </Stack>
  );
}
