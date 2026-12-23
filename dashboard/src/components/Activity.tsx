import {
  Alert,
  AlertDescription,
  Badge,
  Button,
  ButtonLink,
  Container,
  Item,
  ItemContent,
  ItemTitle,
  ItemDescription,
  Label,
  PageHeader,
  Select,
  SelectTrigger,
  SelectValue,
  SelectContent,
  SelectItem,
  Spinner,
  Stack,
  Text,
} from "@alexgorbatchev/shadcn";
import { ArrowLeft, ChevronDown, ListFilter, RefreshCw } from "lucide-react";
import { useState, useEffect, useLayoutEffect } from "react";
import { errorText, statusOf } from "../api";
import { dateText, clockText } from "../format";
import type { IAudit, IEvent } from "../types";
import type { IActivityProps } from "./types";

const categories = [
  { value: "", label: "All activity" },
  { value: "sign_in", label: "Sign-in history" },
  { value: "session", label: "Session history" },
  { value: "access", label: "Access history" },
];
const sources = {
  gateway: "Dashboard sign-in",
  bearer: "API credential",
  viewer: "Viewer credential",
  scheduler: "Scheduled check",
};
const outcomes = {
  succeeded: "Succeeded",
  denied: "Denied",
  failed: "Failed",
  verified: "Verified",
  unverified_selector: "Matched",
  needs_sign_in: "Sign-in required",
};
function context(event: IEvent) {
  return [
    event.actor || "Unidentified",
    event.actor_role === event.actor ? null : event.actor_role,
    event.session_id,
    sources[event.source],
  ]
    .filter(Boolean)
    .join(" · ");
}
function reason(event: IEvent) {
  return [
    event.reason === "X-Session-Lease required" ? "A control lease is required." : event.reason,
    event.count > 1 ? event.count + " requests · Last at " + clockText(event.last_timestamp, true) : "",
  ]
    .filter(Boolean)
    .join(" · ");
}
export function Activity({ client, id, label }: IActivityProps) {
  const [category, setCategory] = useState("");
  const [page, setPage] = useState<IAudit>({ events: [], next_before: null });
  const [query, setQuery] = useState({ before: 0 });
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  useEffect(() => {
    let current = true;
    const params = new URLSearchParams();
    if (id) params.set("session_id", id);
    if (category) params.set("category", category);
    if (query.before) params.set("before", String(query.before));
    void client.broker
      .request<IAudit>("/api/audit?" + params)
      .then((result) => {
        if (!current) return;
        setPage((previous) => (query.before ? { ...result, events: [...previous.events, ...result.events] } : result));
      })
      .catch((reason) => {
        if (!current) return;
        if (statusOf(reason) === 401) client.report(reason);
        else setError(errorText(reason));
      })
      .finally(() => {
        if (current) setLoading(false);
      });
    return () => {
      current = false;
    };
  }, [category, client, id, query]);
  useLayoutEffect(() => {
    void window.scrollTo(0, 0);
  }, []);
  const load = (before = 0) => {
    if (!before) setPage({ events: [], next_before: null });
    setError("");
    setLoading(true);
    setQuery({ before });
  };
  return (
    <Container data-testid="Activity" id="activity" render={<main />} width="xl" padding="panel">
      <Stack gap="panel">
        <Stack align="start">
          <ButtonLink variant="ghost" id="activity-back" href={id ? "#/sessions/" + encodeURIComponent(id) : "#/"}>
            <ArrowLeft size={16} aria-hidden />
            {id ? label : "Sessions"}
          </ButtonLink>
        </Stack>
        <PageHeader
          title="Activity"
          description={id ? label + " · " + id : "All sessions"}
          actions={
            <Stack direction="horizontal" wrap gap="control" align="center">
              <Label htmlFor="activity-category">Show</Label>
              <Select
                items={categories}
                value={category}
                onValueChange={(value) => {
                  setCategory(value ?? "");
                  load();
                }}
              >
                <SelectTrigger id="activity-category">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {categories.map((item) => (
                    <SelectItem key={item.value} value={item.value}>
                      {item.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <Button variant="outline" onClick={() => load()} disabled={loading}>
                <RefreshCw aria-hidden size={16} />
                Refresh
              </Button>
            </Stack>
          }
        />
        {error && (
          <Alert variant="destructive">
            <AlertDescription>{error}</AlertDescription>
            <Button variant="outline" onClick={() => load(query.before)}>
              <RefreshCw size={16} aria-hidden />
              Try again
            </Button>
          </Alert>
        )}
        {!error && !loading && !page.events.length && (
          <Stack align="start" gap="panel-sm">
            <Text role="status" tone="muted">
              {category ? "No activity of this type." : "No activity recorded."}
            </Text>
            {category && (
              <Button
                variant="outline"
                onClick={() => {
                  setCategory("");
                  load();
                }}
              >
                <ListFilter size={16} aria-hidden />
                Show all activity
              </Button>
            )}
          </Stack>
        )}
        <Stack render={<ol />} id="activity-events" aria-label="Audit events" gap="panel-sm">
          {page.events.map((event, index) => (
            <Item key={index} render={<li />} variant="outline">
              <ItemContent>
                <Stack direction="horizontal" justify="between" wrap align="center" gap="control">
                  <Text
                    size="xs"
                    tabular
                    tone="muted"
                    render={<time dateTime={new Date(event.timestamp * 1000).toISOString()} />}
                  >
                    {dateText(event.timestamp, true)}
                  </Text>
                  <Badge
                    data-testid="Activity--outcome"
                    variant={
                      event.outcome === "failed" || event.outcome === "denied"
                        ? "destructive"
                        : event.outcome === "needs_sign_in"
                          ? "warning"
                          : event.status === 204
                            ? "secondary"
                            : "success"
                    }
                  >
                    {event.status === 204 ? "No frame" : outcomes[event.outcome]}
                  </Badge>
                </Stack>
                <ItemTitle wrap>{[event.summary, event.detail].filter(Boolean).join(" · ")}</ItemTitle>
                <ItemDescription wrap>{context(event)}</ItemDescription>
                {(event.reason || event.count > 1) && <Text size="sm">{reason(event)}</Text>}
              </ItemContent>
            </Item>
          ))}
        </Stack>
        {loading && <Spinner aria-label="Loading activity" />}
        {page.next_before !== null && (
          <Button variant="outline" disabled={loading} onClick={() => load(page.next_before ?? 0)}>
            <ChevronDown size={16} aria-hidden />
            Load older activity
          </Button>
        )}
      </Stack>
    </Container>
  );
}
