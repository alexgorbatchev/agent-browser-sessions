import {
  Button,
  ButtonLink,
  Container,
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
  Grid,
  InputGroup,
  InputGroupAddon,
  InputGroupButton,
  InputGroupInput,
  PageHeader,
  Spinner,
  Stack,
  Text,
} from "@alexgorbatchev/shadcn";
import { Activity, Archive, CircleAlert, Inbox, Plus, Search, X } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { priorities } from "../format";
import { keepScroll } from "../scroll";
import { SessionEditor } from "./SessionEditor";
import { SessionCard } from "./SessionCard";
import type { IPageProps } from "./types";

export function SessionList({ client, state }: IPageProps) {
  const [creating, setCreating] = useState(false);
  const searchInput = useRef<HTMLInputElement>(null);
  const {
    sessions,
    role,
    filter,
    view: { isArchive },
    hasLoaded,
    listError,
  } = state;
  useLayoutEffect(() => keepScroll(isArchive ? "archive" : "sessions"), [isArchive]);
  const clear = () => {
    client.filter("");
    searchInput.current?.focus();
  };
  const group = sessions.filter((s) => (s.status === "archived") === isArchive);
  const otherCount = sessions.length - group.length;
  const search = filter.trim().toLowerCase();
  const rows = group
    .filter((s) => (s.label + " " + s.id).toLowerCase().includes(search))
    .sort((a, b) => priorities[a.status] - priorities[b.status] || a.label.localeCompare(b.label));
  const total = group.length === 1 ? "1 session" : group.length + " sessions";
  const empty = group.length
    ? "No matching sessions."
    : isArchive
      ? "No archived sessions."
      : otherCount
        ? "All sessions are archived."
        : "No sessions connected.";
  return (
    <Container data-testid="SessionList" id="overview" render={<main />} width="xl" padding="panel">
      <Stack gap="panel">
        <PageHeader
          title={isArchive ? "Archive" : "Sessions"}
          actions={
            <Stack direction="horizontal" wrap align="center" gap="control">
              <ButtonLink variant="outline" href="#/activity" id="open-activity">
                <Activity size={16} aria-hidden />
                Activity
              </ButtonLink>
              {role === "operator" && !isArchive && (
                <Button onClick={() => setCreating(true)}>
                  <Plus size={16} aria-hidden />
                  New session
                </Button>
              )}
            </Stack>
          }
        />
        {/* On a phone the search takes its own row; beside the count and the archive link it is too narrow to read. */}
        <Stack direction={{ base: "vertical", sm: "horizontal" }} gap="panel-sm">
          {group.length > 0 && (
            <Stack grow>
              <InputGroup>
                <InputGroupAddon>
                  <Search size={16} aria-hidden />
                </InputGroupAddon>
                <InputGroupInput
                  role="searchbox"
                  enterKeyHint="search"
                  ref={searchInput}
                  id="filter"
                  placeholder="Find a session"
                  aria-label="Find a session"
                  autoComplete="off"
                  value={filter}
                  onChange={(event) => client.filter(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Escape" && filter) {
                      event.preventDefault();
                      clear();
                    }
                  }}
                />
                {filter && (
                  <InputGroupAddon align="inline-end">
                    <InputGroupButton size="icon-sm" aria-label="Clear search" onClick={clear}>
                      <X size={16} aria-hidden />
                    </InputGroupButton>
                  </InputGroupAddon>
                )}
              </InputGroup>
            </Stack>
          )}
          <Stack direction="horizontal" align="center" justify="between" gap="panel-sm">
            {hasLoaded && (
              <Text id="summary" tone="muted" aria-live="polite">
                {search ? rows.length + " of " + total : total}
              </Text>
            )}
            {(isArchive || otherCount > 0) && (
              <ButtonLink
                id="show-archive"
                variant="ghost"
                href={isArchive ? "#/" : "#/archive"}
                onClick={() => client.filter("")}
              >
                <Archive size={16} aria-hidden />
                {isArchive ? "All sessions" : "Archive (" + otherCount + ")"}
              </ButtonLink>
            )}
          </Stack>
        </Stack>
        {!hasLoaded && !listError && (
          <Stack role="status" direction="horizontal" align="center" justify="center" padding="section" gap="control">
            <Spinner aria-hidden />
            <Text>{isArchive ? "Loading archive…" : "Loading sessions…"}</Text>
          </Stack>
        )}
        {!hasLoaded && listError && (
          <Empty role="alert">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <CircleAlert aria-hidden />
              </EmptyMedia>
              <EmptyTitle>{isArchive ? "Couldn’t load the archive" : "Couldn’t load sessions"}</EmptyTitle>
              <EmptyDescription>{listError}</EmptyDescription>
            </EmptyHeader>
          </Empty>
        )}
        {hasLoaded && !listError && !rows.length && (
          <Empty>
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <Inbox aria-hidden />
              </EmptyMedia>
              <EmptyDescription role="status">{empty}</EmptyDescription>
            </EmptyHeader>
            {group.length > 0 && (
              <Button variant="outline" onClick={clear}>
                <X size={16} aria-hidden />
                Show all sessions
              </Button>
            )}
          </Empty>
        )}
        <Grid minColumnWidth="lg" align="start" id="cards">
          {rows.map((session) => (
            <SessionCard key={session.id} session={session} role={role} client={client} canPreview={!listError} />
          ))}
        </Grid>
        {creating && <SessionEditor client={client} onClose={() => setCreating(false)} />}
      </Stack>
    </Container>
  );
}
