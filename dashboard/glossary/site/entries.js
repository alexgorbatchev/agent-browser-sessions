// Codes are permanent. Requests, links and media files all refer to them.
export const title = "Browser Sessions Glossary";
export const intro =
  "Use a name or code to ask for changes, like “Make S06 more compact.” Each example lists what you can adjust. All sessions and web pages shown are made up.";
export const app = { name: "Browser sessions", href: "https://github.com/alexgorbatchev/agent-browser-sessions" };

// The part of the interface each example shows, in CSS pixels.
export const size = { width: 480, height: 288 };

// The first letter of each code selects its group.
export const groups = {
  S: "Session list",
  E: "Session form",
  V: "Session view",
  P: "Phone view",
  H: "Sign-in",
  A: "Activity",
  M: "Motion",
};

// Codes of removed entries. Never give one to something else.
export const retired = [];

export const entries = [
  {
    code: "S01",
    name: "Top bar",
    description:
      "The strip above the session list and the activity page, with the home link, the theme menu and Disconnect. Disconnect is absent when an identity provider signs you in.",
    adjustments: [
      ["Height", "The space above and below its buttons."],
      ["Button labels", "Whether narrow windows show words or only icons."],
    ],
    keywords: "header navigation logo home sign out log out",
  },
  {
    code: "S02",
    name: "Theme menu",
    description: "Opens from Theme in the top bar and switches between the system, light and dark looks.",
    adjustments: [
      ["Choices", "Which themes are offered, and their order."],
      ["Selected mark", "How the current theme stands out."],
    ],
    keywords: "dark mode light mode appearance dropdown",
  },
  {
    code: "S03",
    name: "List heading",
    description: "The page title with the Activity and New session buttons beside it.",
    adjustments: [
      ["Title size", "How strongly the page name leads."],
      ["Main button", "Which action has the filled color."],
    ],
    keywords: "sessions title create add button",
  },
  {
    code: "S04",
    name: "Session search",
    description:
      "Filters the cards by name or ID while you type. The count beside it shows how many match, and the cross clears the text.",
    adjustments: [
      ["Width", "How the field shares its row with the count."],
      ["Count wording", "What the text beside the field says while filtering."],
    ],
    keywords: "filter find query summary number",
  },
  {
    code: "S05",
    name: "Archive link",
    description:
      "Leads to the archived sessions and shows how many there are. It appears only when at least one session is archived.",
    adjustments: [
      ["Placement", "Where it sits in the search row."],
      ["Prominence", "How much it looks like a button."],
    ],
    keywords: "archived hidden sessions counter",
  },
  {
    code: "S06",
    name: "Session card",
    description:
      "One session in the list: its name, who controls it, its status, a preview of its browser and two times. Click it to open the session.",
    adjustments: [
      ["Width", "How many cards fit in a row."],
      ["Density", "The space between the parts of a card."],
    ],
    keywords: "tile item profile account",
  },
  {
    code: "S07",
    name: "Status badge",
    description:
      "The colored label on a card: Active, Idle, Needs sign-in, Check failed, Private control, Paused or Archived. Green is in use, amber needs you and red has failed.",
    adjustments: [
      ["Colors", "Which states share a color."],
      ["Wording", "The name of each state."],
    ],
    keywords: "state tag pill chip label",
  },
  {
    code: "S08",
    name: "Browser preview",
    description:
      "The small picture of the session's browser on its card. It updates about once a second while the browser is in use. An idle session keeps its last picture, with the time it was captured.",
    adjustments: [
      ["Size", "How much of the card it fills."],
      ["Caption", "When the capture time is shown."],
    ],
    keywords: "thumbnail screenshot image captured",
  },
  {
    code: "S09",
    name: "Locked card",
    description:
      "A card with a padlock and no preview, used while a session is under private control, paused or archived, or needs a sign-in you may not do.",
    adjustments: [
      ["Padlock", "The icon that marks a hidden browser."],
      ["Explanation", "The line below the name that says why."],
    ],
    keywords: "private hidden protected lock",
  },
  {
    code: "S10",
    name: "Access times",
    description: "When the session was last used and when its page was last refreshed, in your local time.",
    adjustments: [
      ["Format", "Full date and time, or a relative time."],
      ["Columns", "Whether the two times sit side by side."],
    ],
    keywords: "last accessed last refreshed date timestamp",
  },
  {
    code: "S11",
    name: "Loading list",
    description: "Shown below the list heading until the first list of sessions arrives.",
    adjustments: [
      ["Wording", "The text beside the spinner."],
      ["Placeholder", "A spinner, or outlines of the cards to come."],
    ],
    keywords: "loading sessions spinner wait progress skeleton",
  },
  {
    code: "S12",
    name: "No matches",
    description: "Replaces the cards when the search finds nothing, with a button that clears the search.",
    adjustments: [
      ["Button", "The wording of the way back to all sessions."],
      ["Height", "How much space the message takes."],
    ],
    keywords: "empty search no results nothing found",
  },
  {
    code: "S13",
    name: "No sessions",
    description:
      "The empty list before the first session exists. The search field is absent until there is a session to find.",
    adjustments: [
      ["Wording", "What a new operator reads first."],
      ["Next step", "Whether it offers a New session button."],
    ],
    keywords: "empty state first run blank no sessions connected",
  },
  {
    code: "S14",
    name: "List error",
    description: "Replaces the cards when the first list can't be loaded. It retries by itself.",
    adjustments: [
      ["Detail", "How much of the cause is shown."],
      ["Color", "How alarming it looks."],
    ],
    keywords: "failed couldn't load sessions offline unreachable",
  },
  {
    code: "S15",
    name: "Warning banner",
    description:
      "A red message across the page. It appears when an update fails after the page has loaded, or when an action is refused, and what was already loaded stays in place.",
    adjustments: [
      ["Placement", "Below the top bar, or floating over the page."],
      ["Color", "How strongly it stands out."],
    ],
    keywords: "alert notice couldn't refresh stale toast",
  },
  {
    code: "S16",
    name: "Archive page",
    description: "The list of archived sessions. All sessions leads back, and opening a card lets you restore it.",
    adjustments: [
      ["Card content", "Which details matter for an archived session."],
      ["Way back", "Where the All sessions link sits."],
    ],
    keywords: "archived restore old sessions",
  },

  {
    code: "E01",
    name: "New session form",
    description: "The dialog behind New session. It asks for a name, an ID and the page the browser starts from.",
    adjustments: [
      ["Width", "The room for long addresses."],
      ["Field order", "What is asked first."],
    ],
    keywords: "create session dialog modal popup add account",
  },
  {
    code: "E02",
    name: "Scheduled checks section",
    description:
      "The folding part of the form that sets how often a page is revisited and which element proves you are signed in. It starts closed for a new session.",
    adjustments: [
      ["Starting state", "Open or closed when the form appears."],
      ["Examples", "The sample text inside the empty fields."],
    ],
    keywords: "accordion interval selector refresh collapse",
  },
  {
    code: "E03",
    name: "Edit session form",
    description:
      "The same dialog for an existing session. The ID can't be changed, the check page is added and the scheduled checks start open.",
    adjustments: [
      ["Read-only ID", "How clearly it differs from fields you can edit."],
      ["Help text", "The explanation below the last field."],
    ],
    keywords: "settings change rename dialog modal",
  },
  {
    code: "E04",
    name: "Save error",
    description:
      "Appears below the fields when the form can't be saved. It gives the reason and says that your entries are still there.",
    adjustments: [
      ["Wording", "How the reason and the reassurance read."],
      ["Placement", "Below the fields or at the top of the form."],
    ],
    keywords: "not saved failed validation conflict alert",
  },

  {
    code: "V01",
    name: "Session toolbar",
    description:
      "The bar above an open session: the way back, the name, the current mode and the actions. This is its medium-width form, which folds some actions into a menu.",
    adjustments: [
      ["Height", "The space it takes from the browser below."],
      ["Folding", "The window width at which actions move into the menu."],
    ],
    keywords: "header viewer top controls",
  },
  {
    code: "V02",
    name: "Mode badge",
    description:
      "Says what you are doing with the open session, such as Watching, Private control, Connecting or Locked. Phones leave it out, except on a sign-in link.",
    adjustments: [
      ["Wording", "The name of each mode."],
      ["Colors", "Which modes stand out."],
    ],
    keywords: "watching state label live tag",
  },
  {
    code: "V03",
    name: "Controller line",
    description:
      "The gray text beside the mode badge on a wide window. It names who controls the browser, or the sign-in state when nobody does.",
    adjustments: [
      ["Length", "Where a long name is cut off."],
      ["Content", "Which fact is worth this place."],
    ],
    keywords: "agent name owner details info",
  },
  {
    code: "V04",
    name: "Session actions",
    description:
      "The buttons at the right of the toolbar on a wide window: Status, Activity, Reconnect and the control button.",
    adjustments: [
      ["Order", "Which action sits nearest the edge."],
      ["Labels", "Words with icons, or icons alone."],
    ],
    keywords: "buttons toolbar right reconnect status",
  },
  {
    code: "V05",
    name: "More actions menu",
    description:
      "The three-dot menu that holds the toolbar actions a narrower window has no room for. Phones also find the view switch here.",
    adjustments: [
      ["Contents", "Which actions stay visible in the toolbar."],
      ["Order", "What comes first."],
    ],
    keywords: "ellipsis overflow dots dropdown kebab",
  },
  {
    code: "V06",
    name: "Browser stage",
    description:
      "The area that shows the session's browser. While you watch it is a live picture, and with control it also takes your clicks and keys.",
    adjustments: [
      ["Fit", "Whether the browser is scaled to the window."],
      ["Surround", "The color of the bars beside the browser."],
    ],
    keywords: "live view desktop remote screen stream viewer",
  },
  {
    code: "V07",
    name: "Control button",
    description:
      "The filled button that starts and ends private control. It reads Take control while you watch and Release control while you hold the browser.",
    adjustments: [
      ["Color", "Whether ending control looks different from starting it."],
      ["Wording", "The name of each step."],
    ],
    keywords: "take over takeover release done main action",
  },
  {
    code: "V08",
    name: "Desktop view bar",
    description:
      "The extra row on a phone that shows the desktop browser. Fit and Full size change the scale, and Pan lets a finger move the picture instead of clicking in it.",
    adjustments: [
      ["Starting scale", "Fitted or full size when the view opens."],
      ["Placement", "Above the browser or within reach of the thumb."],
    ],
    keywords: "zoom fit full size pan interact hand mobile",
  },
  {
    code: "V09",
    name: "Status details",
    description:
      "The facts that Status opens below the toolbar: browser, sign-in, checks, last check, last selector match, controller and site. Unknown facts are left out.",
    adjustments: [
      ["Columns", "How many facts share a row."],
      ["Order", "Which fact comes first."],
    ],
    keywords: "panel info facts broker state",
  },
  {
    code: "V10",
    name: "Session management",
    description:
      "Edit session, Pause and Archive below the status details, with a line on what they do. They are disabled while someone controls the browser.",
    adjustments: [
      ["Button style", "How much Archive differs from the rest."],
      ["Explanation", "What the line below the buttons warns about."],
    ],
    keywords: "edit pause resume archive restore lifecycle",
  },
  {
    code: "V11",
    name: "Connecting screen",
    description: "Fills the stage while the live view of a running browser is being opened.",
    adjustments: [
      ["Wording", "What the wait is called."],
      ["Spinner size", "How prominent the wait is."],
    ],
    keywords: "loading connecting live viewer wait spinner",
  },
  {
    code: "V12",
    name: "Idle screen",
    description:
      "Fills the stage when the session has no running browser. The gray line sums up its sign-in and checks, and Take control starts the browser.",
    adjustments: [
      ["Summary", "Which facts the gray line includes."],
      ["Last picture", "Whether an old preview is shown instead."],
    ],
    keywords: "no active browser empty not running",
  },
  {
    code: "V13",
    name: "Locked screen",
    description:
      "Fills the stage while another operator has private control. The live picture stays hidden until it is released.",
    adjustments: [
      ["Explanation", "How much it says about who has control."],
      ["Icon", "Whether a padlock marks the state."],
    ],
    keywords: "private control active hidden other operator",
  },
  {
    code: "V14",
    name: "Paused screen",
    description: "Fills the stage of a paused session and offers Resume session.",
    adjustments: [
      ["Reassurance", "What it says about the saved profile."],
      ["Button", "How strongly it invites you to resume."],
    ],
    keywords: "session paused resume stopped",
  },
  {
    code: "V15",
    name: "Archived screen",
    description: "Fills the stage of an archived session and offers Restore session.",
    adjustments: [
      ["Difference", "How clearly it differs from the paused screen."],
      ["Button", "How strongly it invites you to restore."],
    ],
    keywords: "session archived restore",
  },
  {
    code: "V16",
    name: "Control expired screen",
    description:
      "Replaces the browser when your private control ends without you releasing it. You can take control again or go back to watching.",
    adjustments: [
      ["Main choice", "Which of the two buttons is filled."],
      ["Explanation", "What it says about why control ended."],
    ],
    keywords: "lease lost timeout watch live",
  },
  {
    code: "V17",
    name: "Viewer error",
    description: "Fills the stage when the live view can't be opened, with the reason below the title.",
    adjustments: [
      ["Color", "How alarming the title looks."],
      ["Next step", "Whether it offers a way to retry."],
    ],
    keywords: "viewer unavailable failed broken",
  },
  {
    code: "V18",
    name: "Hidden preview screen",
    description:
      "What someone without operator rights sees when a session needs a sign-in. The browser is neither shown nor offered.",
    adjustments: [
      ["Wording", "How it explains who can help."],
      ["Color", "How urgent it looks."],
    ],
    keywords: "preview hidden permission delegate agent restricted",
  },
  {
    code: "V19",
    name: "Missing session screen",
    description: "Shown for a link to a session that doesn't exist or that you may not see.",
    adjustments: [
      ["Way back", "Whether it links to the session list."],
      ["Wording", "Whether it names the missing ID."],
    ],
    keywords: "session unavailable not found 404 broken link",
  },

  {
    code: "P01",
    name: "Address bar",
    description:
      "Back, forward, the page address, reload and full screen for the browser on a phone. A numbered button joins them when several tabs are open.",
    adjustments: [
      ["Button size", "How easy they are to hit."],
      ["Address", "How much of it is shown."],
    ],
    keywords: "mobile browser navigation url back forward reload",
  },
  {
    code: "P02",
    name: "Phone page",
    description:
      "The web page under private control, laid out for the phone's width. Tap to click and drag with one finger to scroll.",
    adjustments: [
      ["Width", "The page width that websites see."],
      ["Sharpness", "The picture's detail against its speed."],
    ],
    keywords: "mobile viewport canvas remote touch stage",
  },
  {
    code: "P03",
    name: "Typing bar",
    description:
      "Sends what you type to the page. It takes its hint from the selected field, and its buttons move between fields, delete and press Enter.",
    adjustments: [
      ["Buttons", "Which keys are offered."],
      ["Visibility", "Always there, or only when a field is selected."],
    ],
    keywords: "keyboard input text enter backspace next field autofill",
  },
  {
    code: "P04",
    name: "Open tabs sheet",
    description:
      "Slides up from the numbered button in the address bar. It switches between tabs and closes the ones a page has opened.",
    adjustments: [
      ["Row height", "How many tabs fit without scrolling."],
      ["Current tab", "How the open tab stands out."],
    ],
    keywords: "tab switcher popup windows drawer",
  },
  {
    code: "P05",
    name: "Option picker",
    description:
      "Replaces a web page's dropdown list with large buttons on a phone. The current choice has a tick, and unavailable choices are faded.",
    adjustments: [
      ["Row height", "How easy the choices are to hit."],
      ["Tick", "How the current choice is marked."],
    ],
    keywords: "select dropdown list choose sheet drawer",
  },
  {
    code: "P06",
    name: "Full-screen buttons",
    description:
      "All that remains above the page in full screen: one button for the typing bar and one that leaves full screen.",
    adjustments: [
      ["Placement", "Above the page or floating over it."],
      ["Fading", "Whether they disappear while you read."],
    ],
    keywords: "fullscreen exit keyboard toggle immersive",
  },
  {
    code: "P07",
    name: "Lost connection message",
    description:
      "Takes the place of the address when the phone view loses its connection. The page below is then the last picture received, and Reconnect is in the More actions menu.",
    adjustments: [
      ["Prominence", "Whether the frozen page is dimmed as well."],
      ["Action", "Whether tapping the message reconnects."],
    ],
    keywords: "disconnected reconnect offline frozen",
  },

  {
    code: "H01",
    name: "Connect form",
    description: "Asks for the access token when no identity provider signs you in.",
    adjustments: [
      ["Width", "How large the form is on a wide window."],
      ["Help", "Whether it says where to find the token."],
    ],
    keywords: "login log in password credential token",
  },
  {
    code: "H02",
    name: "Opening screen",
    description:
      "The first thing a sign-in link shows while it opens the private browser. The second line appears after five seconds.",
    adjustments: [
      ["Patience", "How soon it admits that the wait is long."],
      ["Site name", "How clearly it shows where you will sign in."],
    ],
    keywords: "opening private browser waiting handoff loading",
  },
  {
    code: "H03",
    name: "Opening error",
    description: "Shown when a sign-in link can't open the private browser. Try again starts over.",
    adjustments: [
      ["Reason", "How technical the explanation is."],
      ["Color", "How alarming the title looks."],
    ],
    keywords: "couldn't open failed timed out retry handoff",
  },
  {
    code: "H04",
    name: "Sign-in toolbar",
    description:
      "The toolbar of a browser opened from a sign-in link. Done signing in hands the browser back to the agent.",
    adjustments: [
      ["Button wording", "How it says that you have finished."],
      ["Extras", "Which other actions are shown."],
    ],
    keywords: "done signing in private sign-in handoff finish",
  },
  {
    code: "H05",
    name: "Handed back screen",
    description:
      "Confirms that the agent can continue after you finish signing in. The title says whether the sign-in was verified.",
    adjustments: [
      ["Title", "How it names each result."],
      ["Color", "Whether success is green."],
    ],
    keywords: "sign-in verified success finished close tab",
  },
  {
    code: "H06",
    name: "Open elsewhere screen",
    description: "Shown by a sign-in link while its private browser is already open in another tab.",
    adjustments: [
      ["Way out", "Whether it can move the browser to this tab."],
      ["Wording", "How it tells you which tab to use."],
    ],
    keywords: "another tab duplicate locked busy",
  },
  {
    code: "H07",
    name: "Reload prompt",
    description:
      "Replaces the page when your identity provider's sign-in no longer works. Reload takes you through it again.",
    adjustments: [
      ["Wording", "How it explains what happened."],
      ["Placement", "Whether the message sits beside the button."],
    ],
    keywords: "session ended signed out reconnect identity provider",
  },

  {
    code: "A01",
    name: "Activity heading",
    description: "Names whose activity is listed, and holds the Show filter and Refresh.",
    adjustments: [
      ["Arrangement", "Whether the filter sits beside the title or below it."],
      ["Subtitle", "How the chosen session is named."],
    ],
    keywords: "audit log history title filter refresh",
  },
  {
    code: "A02",
    name: "Activity filter",
    description: "The Show menu, which limits the list to sign-in, session or access history.",
    adjustments: [
      ["Choices", "How activity is divided."],
      ["Control", "A menu, or buttons that are always visible."],
    ],
    keywords: "category type dropdown select show",
  },
  {
    code: "A03",
    name: "Activity entry",
    description:
      "One recorded event: its time, what happened, who did it to which session, and the reason when there is one.",
    adjustments: [
      ["Density", "How many entries fit on the screen."],
      ["Second line", "Which details it includes."],
    ],
    keywords: "event row audit log item",
  },
  {
    code: "A04",
    name: "Outcome badge",
    description:
      "How an event ended. Green is success, amber asks for a sign-in, red was denied or failed and gray had no picture to return.",
    adjustments: [
      ["Colors", "Which outcomes share a color."],
      ["Successes", "Whether ordinary successes need a badge."],
    ],
    keywords: "succeeded denied failed verified result tag",
  },
  {
    code: "A05",
    name: "Repeat count",
    description: "Sums up identical requests made within a minute, with the time of the last one.",
    adjustments: [
      ["Wording", "How the count reads."],
      ["Placement", "On its own line or beside the title."],
    ],
    keywords: "requests grouped collapsed times last at",
  },
  {
    code: "A06",
    name: "Older activity button",
    description: "Adds the next page of events to the end of the list. It disappears when there are no more.",
    adjustments: [
      ["Width", "Full width or only as wide as its text."],
      ["Loading", "On a click, or while scrolling."],
    ],
    keywords: "load more pagination previous history",
  },
  {
    code: "A07",
    name: "No activity",
    description: "Shown when the chosen type has no events, with a button that shows every type again.",
    adjustments: [
      ["Position", "At the left, or centered like the empty session list."],
      ["Button", "The wording of the way back."],
    ],
    keywords: "empty nothing recorded none blank",
  },
  {
    code: "A08",
    name: "Activity error",
    description: "Shown above the events when they can't be loaded. Try again repeats the request.",
    adjustments: [
      ["Button", "Beside the message or below it."],
      ["Color", "How alarming it looks."],
    ],
    keywords: "failed unavailable retry alert",
  },

  {
    code: "M01",
    name: "Loading spinner",
    description: "The turning ring that marks every wait in the application.",
    adjustments: [
      ["Speed", "The time one turn takes."],
      ["Size", "How far it stands out from the text."],
    ],
    keywords: "animation rotate progress busy loader",
    clip: true,
  },
  {
    code: "M02",
    name: "Sheet slide",
    description: "The open tabs sheet and the option picker rise from the bottom edge while the page behind them dims.",
    adjustments: [
      ["Duration", "How quickly a sheet arrives and leaves."],
      ["Dimming", "How dark and blurred the page behind becomes."],
    ],
    keywords: "animation drawer transition bottom rise overlay backdrop",
    clip: true,
  },
];

export function matches(entry, query, group = "") {
  if (!entry.code.startsWith(group)) return false;
  const { code, name, description, adjustments, keywords = "" } = entry;
  const text = normalize([code, groups[code[0]], name, description, ...adjustments.flat(), keywords].join(" "));
  return normalize(query)
    .split(/\s+/)
    .every((word) => text.includes(word));
}

function normalize(text) {
  return text.toLowerCase().replaceAll(/[#-]/g, " ").trim();
}
