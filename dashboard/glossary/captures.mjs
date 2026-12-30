// How to photograph each entry of site/entries.js. `node refresh.mjs --help` lists the commands.
import { setup } from "./demo.mjs";

const port = 47613;
const card = (id) => `a[href="#/sessions/${id}"]`;
const phone = { width: 390, height: 560 };
const tablet = { width: 700, height: 520 };

const press =
  (name, role = "button") =>
  async (page) =>
    page.getByRole(role, { name, exact: true }).click();
/** Take private control of the session on screen and wait for its viewer. */
const control = async (page) => {
  await page.locator("#control").click();
  await page.locator("#desktop, #mobile-canvas").waitFor();
};
/** Wait until the phone view shows its first picture. */
const phoneControl = async (page) => {
  await control(page);
  await page.getByText("orders.example.com/account").first().waitFor();
};
const steps =
  (...actions) =>
  async (page) => {
    for (const action of actions) await action(page);
  };
const see = (text) => async (page) => page.getByText(text).first().waitFor();

const watching = (page) => page.locator("#desktop").waitFor();
/** A sign-in link takes control by itself. */
const opened = steps(watching, see("Done signing in"));
const blur = (page) => page.evaluate(() => document.activeElement?.blur());

/** Sign in with an access token, which only then can be given up again. */
const connect = async (page) => {
  await page.getByLabel("Browser sessions access token").fill("made-up");
  await press("Connect")(page);
  await see("Book orders")(page);
};
const thumbnails = async (page) => {
  for (const id of ["orders", "library"]) await page.locator(card(id) + " img").waitFor();
};
const titled = (page) => page.locator("#stage-title").waitFor();
const failedSave = async (page) => {
  await steps(press("Status"), press("Edit session"))(page);
  await page.getByLabel("Account name").fill("Library books");
  await press("Save changes")(page);
  await see("Your changes were not saved")(page);
};
const expired = async (page) => {
  await control(page);
  await page.getByRole("button", { name: "Release control", exact: true }).waitFor();
  await page.reload();
  await see("Private control expired")(page);
};
/**
 * The desktop starts scrolled to its middle, but the scrollbar may have measured itself before its corner
 * appeared. A scroll event makes it measure again.
 */
const centered = (page) =>
  page.waitForFunction(() => {
    const thumb = document.querySelector("[data-slot=scroll-area-thumb][data-orientation=horizontal]");
    const corner = document.querySelector("[data-slot=scroll-area-scrollbar][data-orientation=vertical]");
    if (!thumb || !corner) return false;
    document.querySelector("[data-slot=scroll-area-viewport]:has(#desktop)").dispatchEvent(new Event("scroll"));
    const [inner, outer] = [thumb, thumb.parentElement].map((element) => element.getBoundingClientRect());
    return (
      outer.right <= corner.getBoundingClientRect().left + 1 &&
      Math.abs(inner.x + inner.right - outer.x - outer.right) < 1
    );
  });
const desktopView = steps(
  phoneControl,
  press("More actions"),
  press("Desktop view", "menuitem"),
  press("Full size"),
  watching,
  centered,
);

const list = (target, more) => ({ target, ...more });
const editor = (more) => ({ target: "[role=dialog]", ...more });
const viewer = (target, more) => ({
  path: "/#/sessions/orders",
  target,
  ...more,
});
const stage = (path, more) => ({
  path,
  target: "#stage",
  viewport: { width: 700, height: 420 },
  prepare: titled,
  ...more,
});
const mobile = (target, more) => ({
  path: "/#/sessions/orders",
  viewport: phone,
  prepare: phoneControl,
  target,
  ...more,
});
const activity = (target, more) => ({
  path: "/#/activity",
  viewport: { width: 700, height: 800 },
  target,
  ...more,
});

/** Runs in the page. Opens and closes the tabs sheet at set times, and holds its transitions at the moment `ms`. */
async function slide(ms) {
  const cues = [
    { at: 700, button: "#mobile-tabs" },
    { at: 2000, button: "#mobile-tab-close-sheet" },
  ].filter(({ at }) => ms >= at);
  if (!cues.length) return;
  const { at, button } = cues.at(-1);
  const held = (globalThis.heldSlide ??= { cues: 0, animations: new Set() });
  if (held.cues < cues.length) {
    held.cues = cues.length;
    held.animations.clear();
    document.querySelector(button).click();
    // The transitions start a few frames after the click.
    for (let i = 0; i < 6; i++) {
      await new Promise(requestAnimationFrame);
      for (const animation of document.getAnimations()) {
        animation.pause();
        held.animations.add(animation);
      }
    }
  }
  for (const animation of held.animations) {
    const isOver = ms - at >= animation.effect.getComputedTiming().endTime;
    if (isOver) {
      animation.finish();
      held.animations.delete(animation);
    } else animation.currentTime = ms - at;
  }
}

/** Where the code of each part starts, as `path#text of that line`. */
const sources = {
  A01: ["src/components/Activity.tsx#<PageHeader"],
  A02: ["src/components/Activity.tsx#const categories = [", "src/components/Activity.tsx#<SelectContent>"],
  A03: ["src/components/Activity.tsx#{page.events.map("],
  A04: ["src/components/Activity.tsx#const outcomes = {", 'src/components/Activity.tsx#event.outcome === "failed" ||'],
  A05: ["src/components/Activity.tsx#function reason("],
  A06: ["src/components/Activity.tsx#{page.next_before !== null && ("],
  A07: ["src/components/Activity.tsx#{!error && !loading && !page.events.length && ("],
  A08: ["src/components/Activity.tsx#{error && ("],
  E01: ["src/components/SessionEditor.tsx#<FormDialog"],
  E02: ['src/components/SessionEditor.tsx#<AccordionItem value="checks">'],
  E03: ["src/components/SessionEditor.tsx#<FormDialog"],
  E04: ["src/components/SessionEditor.tsx#error && (", "src/components/SessionEditor.tsx#function reveal"],
  H01: ['src/components/Dashboard.tsx#<Card id="auth">'],
  H02: ["src/components/SessionViewer.tsx#{!live && (", 'src/presentation.ts#if (attempt?.phase === "opening")'],
  H03: ["src/components/SessionViewer.tsx#{!live && (", 'src/presentation.ts#if (attempt?.phase === "failed")'],
  H04: ["src/components/SessionViewer.tsx#{!fullscreen && (", "src/presentation.ts#if (hasControl)"],
  H05: [
    "src/components/SessionViewer.tsx#{!live && (",
    'src/presentation.ts#mode: "Handed back"',
    "src/presentation.ts#const title =",
  ],
  H06: ["src/components/SessionViewer.tsx#{!live && (", 'src/presentation.ts#title: "Sign-in is open in another tab"'],
  H07: ["src/components/Dashboard.tsx#location.reload()", "src/client.ts#private signOut("],
  M01: ["src/components/SessionList.tsx#{!hasLoaded && !listError && ("],
  M02: ["src/components/MobileViewer.tsx#<Sheet open={tabsOpen}"],
  P01: ["src/components/MobileViewer.tsx#{fullscreen ? ("],
  P02: ['src/components/MobileViewer.tsx#<Stack id="mobile-stage"', "src/mobile.ts#export const connectMobile"],
  P03: ["src/components/MobileViewer.tsx#{(!fullscreen || keyboard) && ("],
  P04: ["src/components/MobileViewer.tsx#<Sheet open={tabsOpen}"],
  P05: ["src/components/MobileViewer.tsx#{selection && ("],
  P06: ["src/components/MobileViewer.tsx#{fullscreen ? ("],
  P07: ["src/components/MobileViewer.tsx#{disconnected ?"],
  S01: ["src/components/Dashboard.tsx#{!viewer && ("],
  S02: ["src/components/Dashboard.tsx#<ThemeMenu"],
  S03: ["src/components/SessionList.tsx#<PageHeader"],
  S04: ["src/components/SessionList.tsx#<InputGroup>", 'src/components/SessionList.tsx#<Text id="summary"'],
  S05: ["src/components/SessionList.tsx#{(isArchive || otherCount > 0) && ("],
  S06: ["src/components/SessionCard.tsx"],
  S07: ["src/components/SessionCard.tsx#const variant =", "src/format.ts#export const names"],
  S08: ["src/components/SessionCard.tsx#{preview && ("],
  S09: ["src/components/SessionCard.tsx#function previewLabel", "src/format.ts#export const masked"],
  S10: ["src/components/SessionCard.tsx#const times = [", "src/components/SessionCard.tsx#<Grid columns={2}"],
  S11: ["src/components/SessionList.tsx#{!hasLoaded && !listError && ("],
  S12: ["src/components/SessionList.tsx#{hasLoaded && !listError && !rows.length && ("],
  S13: [
    "src/components/SessionList.tsx#const empty = group.length",
    "src/components/SessionList.tsx#{hasLoaded && !listError && !rows.length && (",
  ],
  S14: ["src/components/SessionList.tsx#{!hasLoaded && listError && ("],
  S15: ["src/components/Dashboard.tsx#{warning && ("],
  S16: ["src/components/SessionList.tsx#title={isArchive", 'src/components/SessionList.tsx#<Grid minColumnWidth="lg"'],
  V01: ["src/components/SessionViewer.tsx#{!fullscreen && ("],
  V02: ['src/components/SessionViewer.tsx#id="mode"', "src/presentation.ts#export function describe("],
  V03: [
    "src/components/SessionViewer.tsx#{!iconOnly && session && info && (",
    "src/components/SessionViewer.tsx#const info = isHandoff",
  ],
  V04: ['src/components/SessionViewer.tsx#id="viewer-actions"'],
  V05: ["src/components/SessionViewer.tsx#{hasMenu && ("],
  V06: ["src/components/RemoteFrame.tsx", "src/components/SessionViewer.tsx#<RemoteFrame"],
  V07: [
    "src/components/SessionViewer.tsx#const control = action && (",
    "src/components/SessionViewer.tsx#const ControlIcon =",
  ],
  V08: ["src/components/SessionViewer.tsx#{narrow && !mobile && (url ||"],
  V09: [
    "src/components/SessionStatus.tsx#const entries = [",
    "src/components/SessionStatus.tsx#<Grid columns={{ base: 2",
  ],
  V10: ["src/components/SessionStatus.tsx#{session && !state.view.isHandoff"],
  V11: ["src/components/SessionViewer.tsx#{!live && (", 'src/presentation.ts#title: "Connecting live viewer…"'],
  V12: ["src/components/SessionViewer.tsx#{!live && (", "src/presentation.ts#if (!canWatch(session, role))"],
  V13: ["src/components/SessionViewer.tsx#{!live && (", 'src/presentation.ts#title: "Private control active"'],
  V14: ["src/components/SessionViewer.tsx#{!live && (", "src/presentation.ts#if (stopped(session.status))"],
  V15: ["src/components/SessionViewer.tsx#{!live && (", "src/presentation.ts#if (stopped(session.status))"],
  V16: ["src/components/SessionViewer.tsx#{!live && (", "src/presentation.ts#if (expired)"],
  V17: ["src/components/SessionViewer.tsx#{!live && (", "src/presentation.ts#if (watchError)"],
  V18: ["src/components/SessionViewer.tsx#{!live && (", "src/presentation.ts#if (masked(session.status, role))"],
  V19: ["src/components/SessionViewer.tsx#{!live && (", "src/presentation.ts#if (!session || !hasLoaded)"],
};

const settings = {
  url: "http://127.0.0.1:" + port,
  serve: ["node", "glossary/serve.mjs", String(port)],
  root: new URL("..", import.meta.url),
  scale: 2,
  setup,
  // The dashboard polls every second and some scenarios never answer, so silence can't be waited for.
  idle: 2000,
  // The component library draws every control and sets the colors.
  shared: ["src/styles.css", 'package.json#"@alexgorbatchev/shadcn"'],

  screens: {
    "Session list": {
      path: "/?demo=token",
      viewport: { width: 1280, height: 1000 },
      prepare: steps(connect, thumbnails),
      parts: ["S01", "S03", "S04", "S05", "S06", "S07", "S08", "S09", "S10"],
    },
    Archive: { path: "/#/archive", viewport: { width: 1000, height: 420 }, parts: ["S16"] },
    "Session form": {
      path: "/?demo=save-error#/sessions/library",
      viewport: { width: 900, height: 960 },
      prepare: failedSave,
      parts: ["E03", "E02", "E04"],
    },
    "Open session": {
      path: "/#/sessions/orders",
      prepare: steps(watching, press("Status")),
      parts: ["V01", "V02", "V03", "V04", "V06", "V07", "V09", "V10"],
    },
    "Idle session": {
      path: "/#/sessions/library",
      viewport: { width: 1000, height: 560 },
      prepare: titled,
      parts: ["V12"],
    },
    "Control expired": {
      path: "/?demo=expired#/sessions/orders",
      viewport: { width: 1000, height: 560 },
      prepare: expired,
      parts: ["S15", "V16"],
    },
    "Phone, private control": {
      path: "/#/sessions/orders",
      viewport: { width: 390, height: 780 },
      prepare: phoneControl,
      parts: ["V01", "V07", "P01", "P02", "P03"],
    },
    "Phone, open tabs": {
      path: "/?demo=tabs#/sessions/orders",
      viewport: { width: 390, height: 780 },
      prepare: steps(phoneControl, press("Switch tabs")),
      parts: ["P04"],
    },
    "Phone, desktop view": {
      path: "/#/sessions/orders",
      viewport: { width: 390, height: 780 },
      prepare: desktopView,
      parts: ["V01", "V08"],
    },
    Connect: { path: "/?demo=token", viewport: { width: 1000, height: 560 }, parts: ["H01"] },
    "Sign-in link": {
      path: "/sign-in/energy",
      viewport: { width: 1000, height: 660 },
      prepare: opened,
      parts: ["H04", "V06"],
    },
    Activity: {
      path: "/#/activity",
      viewport: { width: 1000, height: 860 },
      prepare: see("Load older activity"),
      parts: ["A01", "A03", "A04", "A05", "A06"],
    },
  },

  captures: {
    S01: {
      path: "/?demo=token",
      viewport: { width: 640, height: 480 },
      target: "header:has(#sign-out)",
      prepare: connect,
      spotlight: true,
    },
    S02: {
      target: "[role=menu]",
      prepare: press("Theme"),
      spotlight: true,
    },
    S03: list("#overview [data-slot=page-header]", {
      viewport: { width: 560, height: 480 },
      spotlight: true,
    }),
    S04: list("#overview [data-slot=input-group]", {
      viewport: { width: 640, height: 480 },
      prepare: async (page) => page.getByRole("searchbox").fill("book"),
      spotlight: true,
    }),
    S05: list("#show-archive", { viewport: { width: 640, height: 480 }, spotlight: true }),
    S06: list(card("orders"), { prepare: (page) => page.locator(card("orders") + " img").waitFor(), spotlight: true }),
    S07: list(card("travel") + " [data-slot=badge]", { spotlight: true }),
    S08: list(card("library") + " figure", {
      prepare: (page) => page.locator(card("library") + " img").waitFor(),
      spotlight: true,
    }),
    S09: list(card("payroll"), { spotlight: true }),
    S10: list(card("energy") + " [data-slot=grid]", {
      spotlight: true,
    }),
    S11: list("[role=status]:has-text('Loading sessions')", {
      path: "/?demo=loading",
      viewport: { width: 640, height: 384 },
      spotlight: true,
    }),
    S12: list("#overview [data-slot=empty]", {
      viewport: { width: 640, height: 480 },
      prepare: async (page) => page.getByRole("searchbox").fill("garden"),
      spotlight: true,
    }),
    S13: list("#overview [data-slot=empty]", {
      path: "/?demo=empty",
      viewport: { width: 640, height: 480 },
      spotlight: true,
    }),
    S14: list("#overview [role=alert]", {
      path: "/?demo=list-error",
      viewport: { width: 640, height: 480 },
      spotlight: true,
    }),
    S15: {
      path: "/?demo=stale",
      viewport: { width: 640, height: 480 },
      target: "#notice",
      spotlight: true,
    },
    S16: list("#overview", { path: "/#/archive", viewport: { width: 640, height: 480 } }),

    E01: editor({ viewport: { width: 640, height: 640 }, prepare: press("New session") }),
    E02: editor({
      viewport: { width: 640, height: 720 },
      target: "[role=dialog] [data-slot=accordion]",
      prepare: steps(press("New session"), press("Scheduled checks"), blur),
      spotlight: true,
    }),
    E03: editor({
      path: "/#/sessions/library",
      viewport: { width: 640, height: 620 },
      prepare: steps(press("Status"), press("Edit session")),
    }),
    E04: editor({
      path: "/?demo=save-error#/sessions/library",
      viewport: { width: 640, height: 900 },
      target: "[role=dialog] [role=alert]",
      prepare: failedSave,
      spotlight: true,
    }),

    V01: viewer("#viewer-toolbar", { viewport: { width: 760, height: 480 }, prepare: watching, spotlight: true }),
    V02: viewer("#mode", { prepare: watching, spotlight: true }),
    V03: viewer("#details", { prepare: watching, spotlight: true }),
    V04: viewer("#viewer-actions", { prepare: watching, spotlight: true }),
    V05: viewer("[role=menu]", { viewport: tablet, prepare: steps(watching, press("More actions")), spotlight: true }),
    V06: viewer("#stage", { viewport: tablet, prepare: watching, spotlight: true }),
    V07: viewer("#control", { prepare: control, spotlight: true }),
    V08: viewer("#detail > [data-slot=stack]:has(button:has-text('Pan'))", {
      viewport: phone,
      prepare: desktopView,
      spotlight: true,
    }),
    V09: {
      path: "/#/sessions/library",
      viewport: { width: 700, height: 480 },
      target: "#status-panel dl",
      prepare: press("Status"),
      spotlight: true,
    },
    V10: {
      path: "/?demo=watched#/sessions/orders",
      viewport: { width: 700, height: 480 },
      target: "#status-panel > [data-slot=stack]",
      prepare: steps(watching, press("Status")),
      spotlight: true,
    },
    V11: stage("/?demo=connecting#/sessions/orders"),
    V12: stage("/#/sessions/library"),
    V13: stage("/#/sessions/payroll"),
    V14: stage("/#/sessions/tickets"),
    V15: stage("/#/sessions/newsletter"),
    V16: stage("/?demo=expired#/sessions/orders", {
      prepare: expired,
    }),
    V17: stage("/?demo=no-viewer#/sessions/orders"),
    V18: stage("/?demo=agent#/sessions/energy"),
    V19: stage("/#/sessions/gone"),

    P01: mobile("#mobile-bar", { spotlight: true }),
    P02: mobile("#mobile-stage", { spotlight: true }),
    P03: mobile("#mobile-input-bar", {
      path: "/?demo=field#/sessions/orders",
      prepare: steps(phoneControl, (page) => page.getByPlaceholder("Email address").waitFor()),
      spotlight: true,
    }),
    P04: mobile("[role=dialog]", {
      path: "/?demo=tabs#/sessions/orders",
      prepare: steps(phoneControl, press("Switch tabs")),
    }),
    P05: mobile("#mobile-select-sheet", { path: "/?demo=options#/sessions/orders" }),
    P06: mobile("[data-testid=MobileViewer] > :first-child", {
      prepare: steps(phoneControl, press("Enter full screen")),
      spotlight: true,
    }),
    P07: mobile("#mobile-url", {
      path: "/?demo=dropped#/sessions/orders",
      prepare: steps(control, see("Disconnected")),
      spotlight: true,
    }),

    H01: {
      path: "/?demo=token",
      viewport: { width: 640, height: 480 },
      target: "#auth",
    },
    H02: stage("/sign-in/energy?demo=opening", { prepare: see("Still waiting for the browser service.") }),
    H03: stage("/sign-in/energy?demo=opening-failed", { prepare: see("Couldn’t open the private browser") }),
    H04: viewer("#viewer-toolbar", {
      path: "/sign-in/energy",
      viewport: { width: 760, height: 480 },
      prepare: opened,
      spotlight: true,
    }),
    H05: stage("/sign-in/energy", {
      prepare: steps(opened, press("Done signing in"), see("Sign-in verified")),
    }),
    H06: stage("/sign-in/energy?demo=elsewhere"),
    H07: {
      path: "/?demo=signed-out",
      viewport: { width: 640, height: 384 },
      target: "main",
    },

    A01: activity("#activity [data-slot=page-header]", { spotlight: true }),
    // Opened with the keyboard: a pointer that leaves the menu may take its highlight away.
    A02: activity("[role=listbox]", {
      prepare: async (page) => {
        await page.locator("#activity-category").press("Enter");
        await page.locator("[role=option][data-highlighted]").waitFor();
      },
      spotlight: true,
    }),
    A03: activity("#activity-events > li:nth-child(3)", { spotlight: true }),
    A04: activity("#activity-events > li:nth-child(4) [data-slot=badge]", { spotlight: true }),
    A05: activity("#activity-events > li:nth-child(1) [data-slot=item-content] > :last-child", { spotlight: true }),
    A06: activity("button:has-text('Load older activity')", { spotlight: true }),
    A07: activity("#activity [data-slot=stack]:has(> [role=status])", {
      path: "/?demo=no-activity#/activity",
      prepare: steps(
        (page) => page.locator("#activity-category").click(),
        press("Sign-in history", "option"),
        see("No activity of this type."),
      ),
      spotlight: true,
    }),
    A08: activity("#activity [role=alert]", { path: "/?demo=activity-error#/activity", spotlight: true }),

    M01: list("[role=status]:has-text('Loading sessions')", {
      path: "/?demo=loading",
      viewport: { width: 320, height: 240 },
      seconds: 2,
      poster: 0.1,
      frame: (page, t) =>
        page.evaluate((ms) => {
          for (const animation of document.getAnimations()) {
            animation.pause();
            animation.currentTime = ms;
          }
        }, t * 2000),
    }),
    M02: mobile("#detail", {
      path: "/?demo=tabs#/sessions/orders",
      viewport: { width: 600, height: 360 },
      seconds: 3,
      poster: 0.5,
      frame: (page, t) => page.evaluate(slide, t * 3000),
    }),
  },
};

for (const [code, capture] of Object.entries(settings.captures)) capture.source = sources[code];

// A click leaves the pointer on what it pressed, which would stay highlighted. Move it to the empty left edge.
for (const capture of [...Object.values(settings.captures), ...Object.values(settings.screens)]) {
  const { prepare, viewport = { width: 1280, height: 800 } } = capture;
  capture.prepare = async (page) => {
    await prepare?.(page);
    await page.mouse.move(0, viewport.height / 2);
  };
}

export default settings;
