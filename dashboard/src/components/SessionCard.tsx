import { Badge, Grid, Item, ItemContent, Stack, Text } from "@alexgorbatchev/shadcn";
import { FramedImage } from "@alexgorbatchev/shadcn/image-viewer";
import { LockKeyhole, Monitor, MonitorPause } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { statusOf } from "../api";
import { browserRunning, cardCheckHint, dateText, masked, names, stopped } from "../format";
import type { ISession } from "../types";
import type { ISessionCardProps } from "./types";

interface IFrame {
  url: string;
  captured: number;
}
const times = [
  { property: "last_accessed", label: "Last accessed" },
  { property: "last_refreshed", label: "Last refreshed" },
] as const;
function previewLabel(session: ISession, role: string) {
  if (session.status === "private") return "Locked in private control";
  if (stopped(session.status)) return "Browser closed";
  if (masked(session.status, role)) return "Sign-in required · Preview hidden";
  return session.controller || session.id;
}

export function SessionCard({ session, client, role, canPreview }: ISessionCardProps) {
  const [frame, setFrame] = useState<IFrame>();
  const ref = useRef<HTMLAnchorElement>(null);
  const { id, status, last_checked } = session;
  const running = browserRunning(session);
  const hidden = masked(status, role);
  const enabled = canPreview && !hidden;
  useEffect(() => {
    if (!enabled) return;
    let disposed = false;
    let pending = false;
    let sampled = false;
    const load = async () => {
      const rect = ref.current?.getBoundingClientRect();
      if (
        !rect ||
        rect.top >= innerHeight ||
        rect.bottom <= 0 ||
        document.hidden ||
        pending ||
        (sampled && status === "idle")
      )
        return;
      pending = true;
      try {
        const result = await client.broker.thumbnail(id);
        if (disposed) return;
        setFrame(result ? { url: URL.createObjectURL(result.blob), captured: result.captured } : undefined);
        sampled = true;
      } catch (error) {
        if (disposed) return;
        setFrame(undefined);
        if (statusOf(error) === 401) client.report(error);
      } finally {
        pending = false;
      }
    };
    void load();
    const timer = window.setInterval(() => void load(), 1000);
    return () => {
      disposed = true;
      window.clearInterval(timer);
      setFrame(undefined);
    };
  }, [client, enabled, id, status, last_checked, running]);
  useEffect(
    () => () => {
      if (frame) URL.revokeObjectURL(frame.url);
    },
    [frame],
  );
  const preview = enabled && frame;
  const variant =
    status === "error"
      ? "destructive"
      : status === "needs_sign_in"
        ? "warning"
        : status === "active"
          ? "success"
          : "secondary";
  return (
    <Item
      data-testid="SessionCard"
      variant="outline"
      data-state={status}
      render={<a ref={ref} href={"#/sessions/" + encodeURIComponent(id)} />}
    >
      <ItemContent>
        <Stack gap="panel-sm">
          <Stack gap="control">
            <Text
              render={<h2 />}
              size="base"
              weight="semibold"
              startEnhancer={
                hidden ? (
                  <LockKeyhole size={16} aria-hidden />
                ) : running ? (
                  <Monitor size={16} aria-hidden />
                ) : (
                  <MonitorPause size={16} aria-hidden />
                )
              }
            >
              {session.label}
            </Text>
            <Text size="sm" tone="muted">
              {previewLabel(session, role)}
            </Text>
          </Stack>
          <Stack direction="horizontal" wrap gap="panel-sm" align="center">
            <Badge variant={variant}>{names[status]}</Badge>
            <Text size="sm" tone="muted">
              {cardCheckHint(session)}
            </Text>
          </Stack>
          {preview && (
            <Stack render={<figure />} gap="control">
              <FramedImage size="fill" alt="Browser preview" draggable={false} src={preview.url} />
              {Boolean(preview.captured) && status === "idle" && (
                <Text render={<figcaption />} tone="muted" size="xs">
                  Captured {dateText(preview.captured)}
                </Text>
              )}
            </Stack>
          )}
          <Grid columns={2} gap="panel-sm">
            {times.map(({ property, label }) => {
              const value = session[property];
              return (
                <Stack gap="none" key={property}>
                  <Text tone="muted" size="xs">
                    {label}
                  </Text>
                  <Text tabular size="sm">
                    {value === undefined || value === null ? (
                      "No record"
                    ) : (
                      <time dateTime={new Date(value * 1000).toISOString()}>{dateText(value)}</time>
                    )}
                  </Text>
                </Stack>
              );
            })}
          </Grid>
        </Stack>
      </ItemContent>
    </Item>
  );
}
