import {
  Accordion,
  AccordionContent,
  AccordionItem,
  AccordionTrigger,
  FormDialog,
  Field,
  FieldDescription,
  FieldGroup,
  FieldLabel,
  Input,
} from "@alexgorbatchev/shadcn";
import { useState } from "react";
import type { ComponentProps } from "react";
import { base, errorText, statusOf } from "../api";
import type { ISettings } from "../types";
import type { IEditorProps } from "./types";

function settings(data: FormData): ISettings {
  return {
    label: String(data.get("label")),
    url: String(data.get("url")),
    check_url: String(data.get("check_url") || "") || null,
    ready_selector: String(data.get("selector") || ""),
    refresh_seconds: Number(data.get("interval")),
  };
}
/**
 * Brings the error into view: it follows the fields, which can fill the dialog's scroll area. The scrollbar that the
 * error can add rewraps its text, so this follows the alert's size.
 */
function reveal(message: HTMLElement | null): VoidFunction | undefined {
  const alert = message?.closest("[role=alert]");
  if (!alert) return undefined;
  const observer = new ResizeObserver(() => alert.scrollIntoView({ block: "end" }));
  observer.observe(alert);
  return () => observer.disconnect();
}
function sentence(text: string): string {
  return /[.!?]$/.test(text) ? text : text + ".";
}
export function SessionEditor({ client, session, onClose }: IEditorProps) {
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const submit: ComponentProps<typeof FormDialog>["onSubmit"] = async (event) => {
    event.preventDefault();
    if (saving) return;
    const data = new FormData(event.currentTarget);
    const id = session?.id ?? String(data.get("id"));
    const values = settings(data);
    setSaving(true);
    setError("");
    try {
      if (session) {
        const original: ISettings = {
          label: session.label,
          url: session.url,
          check_url: session.check_url || null,
          ready_selector: session.ready_selector || "",
          refresh_seconds: session.refresh_seconds || 0,
        };
        const changes = Object.entries(values).filter(([key, value]) => Reflect.get(original, key) !== value);
        if (changes.length)
          await client.broker.command(base(id), { method: "PATCH", body: Object.fromEntries(changes) });
      } else {
        const { label, url, refresh_seconds, ready_selector } = values;
        await client.broker.command("/api/sessions", {
          method: "POST",
          body: {
            id,
            label,
            url,
            refresh_seconds: refresh_seconds || undefined,
            ready_selector: ready_selector || undefined,
          },
        });
      }
      onClose();
      if (session) void client.refresh();
      else location.hash = "/sessions/" + encodeURIComponent(id);
    } catch (reason) {
      if (statusOf(reason) === 401) client.report(reason);
      else setError(errorText(reason));
      setSaving(false);
    }
  };
  return (
    <FormDialog
      data-testid="SessionEditor"
      open
      title={session ? "Edit session" : "New session"}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      isBusy={saving}
      error={
        error && (
          <span ref={reveal}>
            {session ? "Your changes were not saved. " : "The session was not created. "}
            {sentence(error)} Your entries are still here, so you can try again.
          </span>
        )
      }
      onSubmit={submit}
      submitLabel={saving ? "Saving…" : session ? "Save changes" : "Create session"}
    >
      <FieldGroup>
        <Field>
          <FieldLabel htmlFor="account-label">Account name</FieldLabel>
          <Input
            id="account-label"
            name="label"
            required
            maxLength={100}
            placeholder="Shopping account"
            defaultValue={session?.label}
          />
        </Field>
        <Field>
          <FieldLabel htmlFor="account-id">Session ID{session ? " (read-only)" : ""}</FieldLabel>
          <Input
            id="account-id"
            name="id"
            required
            maxLength={64}
            pattern="[a-z0-9\-]+"
            placeholder="shopping"
            title="Use lowercase letters, digits and hyphens."
            readOnly={Boolean(session)}
            defaultValue={session?.id}
          />
        </Field>
        <Field>
          <FieldLabel htmlFor="account-url">Starting page</FieldLabel>
          <Input
            id="account-url"
            name="url"
            type="url"
            required
            placeholder="https://example.com/account"
            defaultValue={session?.url}
          />
        </Field>
      </FieldGroup>
      <Accordion defaultValue={session ? ["checks"] : []}>
        <AccordionItem value="checks">
          <AccordionTrigger>Scheduled checks</AccordionTrigger>
          <AccordionContent keepMounted>
            <FieldGroup>
              {session && (
                <Field>
                  <FieldLabel htmlFor="check-url">Check page</FieldLabel>
                  <Input
                    id="check-url"
                    name="check_url"
                    type="url"
                    placeholder="Use starting page"
                    defaultValue={session.check_url || ""}
                  />
                </Field>
              )}
              <Field>
                <FieldLabel htmlFor="interval">Interval in seconds</FieldLabel>
                <Input
                  id="interval"
                  name="interval"
                  type="number"
                  min={30}
                  step={1}
                  placeholder="Off"
                  defaultValue={session?.refresh_seconds || ""}
                />
              </Field>
              <Field>
                <FieldLabel htmlFor="selector">Signed-in element (CSS selector)</FieldLabel>
                <Input
                  id="selector"
                  name="selector"
                  placeholder="e.g. #account-menu"
                  defaultValue={session?.ready_selector}
                />
              </Field>
              {session && (
                <FieldDescription>
                  Leave the interval blank to pause checks. Changing the check page or selector resets verification.
                </FieldDescription>
              )}
            </FieldGroup>
          </AccordionContent>
        </AccordionItem>
      </Accordion>
    </FormDialog>
  );
}
