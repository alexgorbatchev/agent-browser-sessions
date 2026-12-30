import {
  Alert,
  AlertDescription,
  AlertTitle,
  Button,
  ButtonLink,
  Card,
  CardHeader,
  CardContent,
  CardTitle,
  Container,
  DensityProvider,
  Field,
  FieldLabel,
  Heading,
  Input,
  Separator,
  Spinner,
  Stack,
  Text,
  ThemeMenu,
} from "@alexgorbatchev/shadcn";
import { ArrowRight, LogOut, PanelsTopLeft, RefreshCw } from "lucide-react";
import { useEffect, useSyncExternalStore } from "react";
import { useMediaQuery } from "usehooks-ts";
import { Activity } from "./Activity";
import { SessionList } from "./SessionList";
import { SessionViewer } from "./SessionViewer";
import type { IClientProps } from "./types";

export function Dashboard({ client }: IClientProps) {
  const state = useSyncExternalStore(client.subscribe, client.snapshot);
  const compact = useMediaQuery("(max-width: 28rem)");
  useEffect(() => client.start(), [client]);
  const { role, isGateway, isConnecting, view, sessions, notice, listError } = state;
  const session = sessions.find((row) => row.id === view.id);
  const label = session?.label ?? view.id;
  const current = view.isActivity ? (label ? label + " activity" : "Activity") : label;
  const viewer = role && view.id && !view.isActivity;
  const warning = notice || ((state.hasLoaded || view.isActivity) && listError);
  return (
    <DensityProvider data-testid="Dashboard" density="desktop" touchOnMobile>
      <title>{current ? current + " · Browser sessions" : "Browser sessions"}</title>
      <Stack height={viewer ? "viewport" : "min-viewport"} gap="none">
        {!viewer && (
          <>
            <Container width="xl" padding="panel">
              <Stack render={<header />} direction="horizontal" justify="between" align="center">
                <ButtonLink href="#/" variant="plain" aria-label="Browser sessions home">
                  <PanelsTopLeft aria-hidden size={18} />
                  Browser sessions
                </ButtonLink>
                <Stack direction="horizontal" align="center" gap="control">
                  <ThemeMenu aria-label="Theme" label={compact && Boolean(role) && !isGateway ? undefined : "Theme"} />
                  {role && !isGateway && (
                    <Button
                      id="sign-out"
                      aria-label="Disconnect"
                      title="Disconnect"
                      size={compact ? "icon" : "default"}
                      variant="ghost"
                      onClick={client.disconnect}
                    >
                      <LogOut aria-hidden size={16} />
                      {!compact && "Disconnect"}
                    </Button>
                  )}
                </Stack>
              </Stack>
            </Container>
            <Separator />
          </>
        )}
        {warning && (
          <Alert id="notice" variant="destructive">
            {!notice && <AlertTitle>Couldn’t refresh sessions</AlertTitle>}
            <AlertDescription>{warning}</AlertDescription>
          </Alert>
        )}
        {!role && (
          <Stack render={<main />} justify="center" align="center" grow>
            <Container width="sm" padding="panel">
              {isConnecting ? (
                <Stack align="center">
                  <Spinner />
                  <Text role="status">Connecting…</Text>
                </Stack>
              ) : isGateway ? (
                <Stack align="center">
                  <Button onClick={() => location.reload()}>
                    <RefreshCw size={16} aria-hidden />
                    Reload
                  </Button>
                </Stack>
              ) : (
                <Card id="auth">
                  <CardHeader>
                    <CardTitle>
                      <Heading level={1}>Connect</Heading>
                    </CardTitle>
                  </CardHeader>
                  <CardContent>
                    <form
                      id="connect"
                      method="post"
                      onSubmit={(event) => {
                        event.preventDefault();
                        const form = event.currentTarget;
                        const token = String(new FormData(form).get("token") ?? "");
                        form.reset();
                        void client.connect(token);
                      }}
                    >
                      <Stack gap="field">
                        <Field>
                          <FieldLabel htmlFor="credential">Browser sessions access token</FieldLabel>
                          <Input
                            type="password"
                            id="credential"
                            name="token"
                            required
                            autoComplete="off"
                            spellCheck={false}
                          />
                        </Field>
                        <Button type="submit" fullWidth>
                          Connect
                          <ArrowRight size={16} aria-hidden />
                        </Button>
                      </Stack>
                    </form>
                  </CardContent>
                </Card>
              )}
            </Container>
          </Stack>
        )}
        {role &&
          (view.isActivity ? (
            <Activity key={view.id} client={client} id={view.id} label={label} />
          ) : view.id ? (
            <SessionViewer key={view.id + String(state.hasControl)} state={state} client={client} />
          ) : (
            <SessionList state={state} client={client} />
          ))}
      </Stack>
    </DensityProvider>
  );
}
