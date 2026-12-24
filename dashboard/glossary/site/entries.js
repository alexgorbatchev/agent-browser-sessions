// Codes are permanent. Requests, links and media files all refer to them.
export const title = "Browser Sessions Glossary";
export const intro =
  "Use a name or code to ask for changes, like “Make S06 more compact.” Each example lists what you can adjust. All sessions and web pages shown are made up.";
export const app = { name: "Browser sessions" };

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
      ["Width", "Its contents line up with the cards; they could reach the window's edges."],
      ["On a phone", "Theme and Disconnect shrink to icons when both are shown; the home link could shrink too."],
      ["Scrolling", "It leaves with the page; it could stay in view."],
    ],
    keywords: "header navigation logo home sign out log out",
  },
  {
    code: "S02",
    name: "Theme menu",
    description: "Opens from Theme in the top bar and switches between the system, light and dark looks.",
    adjustments: [
      ["Form", "A menu that opens; one button could step through the three looks."],
      ["Button icon", "It shows the chosen look; it could show the look in effect when System is chosen."],
    ],
    keywords: "dark mode light mode appearance dropdown",
  },
  {
    code: "S03",
    name: "List heading",
    description: "The page title with the Activity and New session buttons beside it.",
    adjustments: [
      ["Main action", "New session is the filled button; Activity could be equal to it."],
      ["Session count", "It sits in the row below; it could follow the title."],
    ],
    keywords: "sessions title create add button",
  },
  {
    code: "S04",
    name: "Session search",
    description:
      "Filters the cards by name or ID while you type. The count beside it shows how many match, and the cross clears the text.",
    adjustments: [
      ["What it searches", "Names and IDs; it could include the website and the controller."],
      ["Leaving", "The text stays when you open a session and return; it could clear."],
      ["Shortcut", "You click into it; a key could move there."],
    ],
    keywords: "filter find query summary number",
  },
  {
    code: "S05",
    name: "Archive link",
    description:
      "Leads to the archived sessions and shows how many there are. It appears only when at least one session is archived.",
    adjustments: [
      ["Placement", "At the end of the search row; it could sit beside Activity."],
      ["Empty archive", "It is absent; it could stay with a zero."],
    ],
    keywords: "archived hidden sessions counter",
  },
  {
    code: "S06",
    name: "Session card",
    description:
      "One session in the list: its name, who controls it, its status, a preview of its browser and two times. Click it to open the session.",
    adjustments: [
      ["Columns", "As many as fit the window; the cards could be a list with one row each."],
      ["Order", "Sessions that need you come first; it could be the last used."],
      ["Height", "Each card is as tall as its content; cards in a row could match."],
    ],
    keywords: "tile item profile account",
  },
  {
    code: "S07",
    name: "Status badge",
    description:
      "The colored label on a card: Active, Idle, Needs sign-in, Check failed, Private control, Paused or Archived. Green is in use, amber needs you and red has failed.",
    adjustments: [
      ["Emphasis", "Every state has a badge; Idle could go without one."],
      ["Placement", "Below the name; it could sit in the card's corner."],
    ],
    keywords: "state tag pill chip label",
  },
  {
    code: "S08",
    name: "Browser preview",
    description:
      "The small picture of the session's browser on its card. It updates about once a second while the browser is in use. An idle session keeps its last picture, with the time it was captured.",
    adjustments: [
      ["Size", "It fills the card's width; it could be a small picture beside the name."],
      ["Idle sessions", "The last picture stays; it could be dimmed to look old."],
      ["Rate", "About once a second while visible; it could be slower to save traffic."],
    ],
    keywords: "thumbnail screenshot image captured",
  },
  {
    code: "S09",
    name: "Locked card",
    description:
      "A card with a padlock and no preview, used while a session is under private control, paused or archived, or needs a sign-in you may not do.",
    adjustments: [
      ["Preview space", "It collapses, so the card is short; it could stay as a gray box with the padlock."],
      ["Icon", "The same padlock for every reason; paused could have its own."],
    ],
    keywords: "private hidden protected lock",
  },
  {
    code: "S10",
    name: "Access times",
    description: "When the session was last used and when its page was last refreshed, in your local time.",
    adjustments: [
      ["Format", "Date and time; it could say how long ago."],
      ["Number", "Two times are shown; the card could keep only the last access."],
    ],
    keywords: "last accessed last refreshed date timestamp",
  },
  {
    code: "S11",
    name: "Loading list",
    description: "Shown below the list heading until the first list of sessions arrives.",
    adjustments: [
      ["Form", "A spinner with text; it could be outlines of the cards to come."],
      ["Delay", "It appears at once; it could wait a moment so that fast loads don't flash."],
    ],
    keywords: "loading sessions spinner wait progress skeleton",
  },
  {
    code: "S12",
    name: "No matches",
    description: "Replaces the cards when the search finds nothing, with a button that clears the search.",
    adjustments: [
      ["Way back", "A button below the message; the cross in the field could be enough."],
      ["Archived matches", "They are not mentioned; the message could offer them."],
    ],
    keywords: "empty search no results nothing found",
  },
  {
    code: "S13",
    name: "No sessions",
    description:
      "The empty list before the first session exists. The search field is absent until there is a session to find.",
    adjustments: [
      ["Next step", "New session stays in the heading; the message could hold a button too."],
      ["Help", "One line only; it could explain what a session is for."],
    ],
    keywords: "empty state first run blank no sessions connected",
  },
  {
    code: "S14",
    name: "List error",
    description: "Replaces the cards when the first list can't be loaded. It retries by itself.",
    adjustments: [
      ["Retry", "It happens by itself; a button could do it at once."],
      ["Heading buttons", "New session stays available; it could be disabled until the service answers."],
    ],
    keywords: "failed couldn't load sessions offline unreachable",
  },
  {
    code: "S15",
    name: "Warning banner",
    description:
      "A red message across the page. It appears when an update fails after the page has loaded, or when an action is refused, and what was already loaded stays in place.",
    adjustments: [
      ["Placement", "It pushes the page down; it could float over it."],
      ["Closing", "It stays until the cause is gone or you move on; it could have a close button."],
    ],
    keywords: "alert notice couldn't refresh stale toast",
  },
  {
    code: "S16",
    name: "Archive page",
    description: "The list of archived sessions. All sessions leads back, and opening a card lets you restore it.",
    adjustments: [
      ["Cards", "The same as in the session list; they could be compact rows."],
      ["Restoring", "You open the session first; the card could have a Restore button."],
    ],
    keywords: "archived restore old sessions",
  },

  {
    code: "E01",
    name: "New session form",
    description: "The dialog behind New session. It asks for a name, an ID and the page the browser starts from.",
    adjustments: [
      ["Form", "A dialog over the list; it could be a page of its own."],
      ["Session ID", "You type it; it could be suggested from the name."],
      ["Checks", "Folded away at the end; they could be a second step."],
    ],
    keywords: "create session dialog modal popup add account",
  },
  {
    code: "E02",
    name: "Scheduled checks section",
    description:
      "The folding part of the form that sets how often a page is revisited and which element proves you are signed in. It starts closed for a new session.",
    adjustments: [
      ["Starting state", "Closed for a new session and open for an existing one; it could always be open."],
      ["Interval", "A number of seconds; it could be a choice such as every 15 minutes."],
      ["Testing", "The element is only tried by a check; a button could try it here."],
    ],
    keywords: "accordion interval selector refresh collapse",
  },
  {
    code: "E03",
    name: "Edit session form",
    description:
      "The same dialog for an existing session. The ID can't be changed, the check page is added and the scheduled checks start open.",
    adjustments: [
      ["Read-only ID", "A gray field; it could be plain text below the title."],
      ["Saving", "Everything at once with Save changes; each field could save by itself."],
    ],
    keywords: "settings change rename dialog modal",
  },
  {
    code: "E04",
    name: "Save error",
    description:
      "Appears below the fields when the form can't be saved. It gives the reason and says that your entries are still there.",
    adjustments: [
      ["Placement", "After the last field; it could sit beside the field at fault."],
      ["Scrolling", "The form scrolls to it; it could stay fixed above the buttons."],
    ],
    keywords: "not saved failed validation conflict alert",
  },

  {
    code: "V01",
    name: "Session toolbar",
    description:
      "The bar above an open session: the way back, the name, the current mode and the actions. This is its medium-width form, which folds some actions into a menu.",
    adjustments: [
      ["Folding", "Reconnect and Activity move to the menu on medium windows; Status could follow them."],
      ["Name", "It takes the free space and is cut off when long; it could wrap."],
      ["Visibility", "It always shows; it could hide while you work in the browser."],
    ],
    keywords: "header viewer top controls",
  },
  {
    code: "V02",
    name: "Mode badge",
    description:
      "Says what you are doing with the open session, such as Watching, Private control, Connecting or Locked. Phones leave it out, except on a sign-in link.",
    adjustments: [
      ["Phones", "It is left out during private control and while watching; it could be a colored dot."],
      ["Placement", "Beside the actions; it could follow the session's name."],
    ],
    keywords: "watching state label live tag",
  },
  {
    code: "V03",
    name: "Controller line",
    description:
      "The gray text beside the mode badge on a wide window. It names who controls the browser, or the sign-in state when nobody does.",
    adjustments: [
      ["Content", "One fact, the controller or the sign-in state; it could show both."],
      ["Narrow windows", "It disappears; it could move below the name."],
    ],
    keywords: "agent name owner details info",
  },
  {
    code: "V04",
    name: "Session actions",
    description:
      "The buttons at the right of the toolbar on a wide window: Status, Activity, Reconnect and the control button.",
    adjustments: [
      ["Order", "The control button is at the end, before Disconnect when that is shown; it could come first."],
      ["Labels", "Icons with words; it could be icons alone."],
    ],
    keywords: "buttons toolbar right reconnect status",
  },
  {
    code: "V05",
    name: "More actions menu",
    description:
      "The three-dot menu that holds the toolbar actions a narrower window has no room for. Phones also find the view switch here.",
    adjustments: [
      ["Contents", "Only what the toolbar has no room for; it could always list every action."],
      ["Phones", "The view switch is in here; it could be a button in the toolbar."],
    ],
    keywords: "ellipsis overflow dots dropdown kebab",
  },
  {
    code: "V06",
    name: "Browser stage",
    description:
      "The area that shows the session's browser. While you watch it is a live picture, and with control it also takes your clicks and keys.",
    adjustments: [
      ["Scale", "The browser is fitted to the window; it could be shown at full size with scrolling."],
      ["Before control", "Clicks do nothing while you watch; a click could offer to take control."],
    ],
    keywords: "live view desktop remote screen stream viewer",
  },
  {
    code: "V07",
    name: "Control button",
    description:
      "The filled button that starts and ends private control. It reads Take control while you watch and Release control, or Done on a phone, while you hold the browser.",
    adjustments: [
      ["Ending control", "The same filled button as for starting; it could be outlined."],
      ["Interrupting", "It takes over from an agent at once; it could ask first."],
    ],
    keywords: "take over takeover release done main action",
  },
  {
    code: "V08",
    name: "Desktop view bar",
    description:
      "The extra row on a phone that shows the desktop browser. Fit and Full size change the scale, and Pan lets a finger move the picture instead of clicking in it.",
    adjustments: [
      ["Row", "It takes a row of its own below the toolbar; it could float over the browser."],
      ["Moving", "Pan is a mode you switch on; two fingers could always move the picture."],
    ],
    keywords: "zoom fit full size pan interact hand mobile",
  },
  {
    code: "V09",
    name: "Status details",
    description:
      "The facts that Status opens below the toolbar: browser, sign-in, checks, last check, last selector match, controller and site. Unknown facts are left out.",
    adjustments: [
      ["Unknown facts", "They are left out; they could stay with a dash."],
      ["Placement", "It pushes the browser down; it could open beside it."],
    ],
    keywords: "panel info facts broker state",
  },
  {
    code: "V10",
    name: "Session management",
    description:
      "Edit session, Pause and Archive below the status details, with a line on what they do. They are disabled while someone controls the browser.",
    adjustments: [
      ["While controlled", "The buttons are disabled with a line that says why; they could be hidden."],
      ["Archive", "It acts at once; it could ask first."],
      ["Reach", "It is behind Status; Edit session could be in the toolbar."],
    ],
    keywords: "edit pause resume archive restore lifecycle",
  },
  {
    code: "V11",
    name: "Connecting screen",
    description: "Fills the stage while the live view of a running browser is being opened.",
    adjustments: [
      ["Last picture", "The stage is empty; it could show the last preview, dimmed."],
      ["Take control", "It stays available during the wait; it could be disabled."],
    ],
    keywords: "loading connecting live viewer wait spinner",
  },
  {
    code: "V12",
    name: "Idle screen",
    description:
      "Fills the stage when the session has no running browser. The gray line sums up its sign-in and checks, and Take control starts the browser.",
    adjustments: [
      ["Last picture", "The stage is empty; it could show the last preview."],
      ["Summary", "Sign-in and checks run together in one line; they could be a short list."],
    ],
    keywords: "no active browser empty not running",
  },
  {
    code: "V13",
    name: "Locked screen",
    description:
      "Fills the stage while another operator has private control. The live picture stays hidden until it is released.",
    adjustments: [
      ["Who", "It says another operator; it could give the name."],
      ["Request", "You can only wait; a button could ask for control."],
    ],
    keywords: "private control active hidden other operator",
  },
  {
    code: "V14",
    name: "Paused screen",
    description: "Fills the stage of a paused session and offers Resume session.",
    adjustments: [
      ["Resuming", "One button brings everything back; it could offer to resume without the checks."],
      ["Since when", "It doesn't say; it could show when the session was paused."],
    ],
    keywords: "session paused resume stopped",
  },
  {
    code: "V15",
    name: "Archived screen",
    description: "Fills the stage of an archived session and offers Restore session.",
    adjustments: [
      ["Difference", "It looks like the paused screen; it could have its own icon."],
      ["Restoring", "It stays on this page; it could return to the session list."],
    ],
    keywords: "session archived restore",
  },
  {
    code: "V16",
    name: "Control expired screen",
    description:
      "Replaces the browser when your private control ends without you releasing it. You can take control again or go back to watching.",
    adjustments: [
      ["Main choice", "Take control is filled; Watch live could be."],
      ["Notice", "A failed return shows the reason twice, in the banner and here; once could be enough."],
    ],
    keywords: "lease lost timeout watch live",
  },
  {
    code: "V17",
    name: "Viewer error",
    description: "Fills the stage when the live view can't be opened, with the reason below the title.",
    adjustments: [
      ["Retry", "It tries again by itself; it could say so or have a button."],
      ["Cause", "The service's own words; it could be a plain explanation."],
    ],
    keywords: "viewer unavailable failed broken",
  },
  {
    code: "V18",
    name: "Hidden preview screen",
    description:
      "What someone without operator rights sees when a session needs a sign-in. The browser is neither shown nor offered.",
    adjustments: [
      ["Next step", "It only explains; it could offer to notify an operator."],
      ["Status", "The sign-in state stays readable under Status; it could be shown here."],
    ],
    keywords: "preview hidden permission delegate agent restricted",
  },
  {
    code: "V19",
    name: "Missing session screen",
    description: "Shown for a link to a session that doesn't exist or that you may not see.",
    adjustments: [
      ["Way back", "The arrow in the toolbar; the message could link to the list."],
      ["Missing ID", "It is only the page's title; the message could name it."],
    ],
    keywords: "session unavailable not found 404 broken link",
  },

  {
    code: "P01",
    name: "Address bar",
    description:
      "Back, forward, the page address, reload and full screen for the browser on a phone. A numbered button joins them when several tabs are open.",
    adjustments: [
      ["Placement", "Above the page; it could sit below, near the thumb."],
      ["Address", "You can only read it; it could take a new address."],
      ["Tabs", "The number appears with a second tab; it could always show."],
    ],
    keywords: "mobile browser navigation url back forward reload",
  },
  {
    code: "P02",
    name: "Phone page",
    description:
      "The web page under private control, laid out for the phone's width. Tap to click and drag with one finger to scroll.",
    adjustments: [
      ["Layout", "The website sees a phone; it could keep the desktop layout, zoomed out."],
      ["Zoom", "Two fingers don't enlarge it; they could."],
    ],
    keywords: "mobile viewport canvas remote touch stage",
  },
  {
    code: "P03",
    name: "Typing bar",
    description:
      "Sends what you type to the page. It takes its hint from the selected field, and its buttons move between fields, delete and press Enter.",
    adjustments: [
      ["Visibility", "Always there outside full screen; it could appear only when a field is selected."],
      ["Keys", "Previous, next, delete and Enter; it could add Tab and the arrow keys."],
    ],
    keywords: "keyboard input text enter backspace next field autofill",
  },
  {
    code: "P04",
    name: "Open tabs sheet",
    description:
      "Slides up from the numbered button in the address bar. It switches between tabs and closes the ones a page has opened.",
    adjustments: [
      ["Form", "A sheet with a list; it could show a small picture of each tab."],
      ["First tab", "It can't be closed; it could be, once another is open."],
    ],
    keywords: "tab switcher popup windows drawer",
  },
  {
    code: "P05",
    name: "Option picker",
    description:
      "Replaces a web page's dropdown list with large buttons on a phone. The current choice has a tick, and unavailable choices are faded.",
    adjustments: [
      ["Choosing", "One tap picks and closes when only one choice is allowed; it could wait for Done."],
      ["Long lists", "Every choice is listed; a search field could shorten it."],
    ],
    keywords: "select dropdown list choose sheet drawer",
  },
  {
    code: "P06",
    name: "Full-screen buttons",
    description:
      "All that remains above the page in full screen: one button for the typing bar and one that leaves full screen.",
    adjustments: [
      ["Room", "They take a row above the page; they could float over it."],
      ["Fading", "They stay visible; they could disappear while you read."],
    ],
    keywords: "fullscreen exit keyboard toggle immersive",
  },
  {
    code: "P07",
    name: "Lost connection message",
    description:
      "Takes the place of the address when the phone view loses its connection. The page below is then the last picture received, and Reconnect is in the More actions menu.",
    adjustments: [
      ["Frozen page", "It looks alive; it could be dimmed."],
      ["Reconnecting", "You open the menu; a tap on the message could do it."],
    ],
    keywords: "disconnected reconnect offline frozen",
  },

  {
    code: "H01",
    name: "Connect form",
    description: "Asks for the access token when no identity provider signs you in.",
    adjustments: [
      ["Help", "It doesn't say where the token comes from; it could."],
      ["Remembering", "The token lasts as long as the browser tab; it could stay longer."],
    ],
    keywords: "login log in password credential token",
  },
  {
    code: "H02",
    name: "Opening screen",
    description:
      "The first thing a sign-in link shows while it opens the private browser. The second line appears after five seconds.",
    adjustments: [
      ["Long waits", "A second line appears after a while; it could count the time."],
      ["Cancelling", "The arrow leaves the page; a button could cancel."],
    ],
    keywords: "opening private browser waiting handoff loading",
  },
  {
    code: "H03",
    name: "Opening error",
    description: "Shown when a sign-in link can't open the private browser. Try again starts over.",
    adjustments: [
      ["Reason", "It names the service's error; it could suggest what to do."],
      ["Retry", "You press the button; it could retry once by itself."],
    ],
    keywords: "couldn't open failed timed out retry handoff",
  },
  {
    code: "H04",
    name: "Sign-in toolbar",
    description:
      "The toolbar of a browser opened from a sign-in link. Done signing in hands the browser back to the agent.",
    adjustments: [
      ["Finishing", "You say when you are done; it could finish when the sign-in is detected."],
      ["Extras", "Status and the menu stay; they could be left out for a single task."],
    ],
    keywords: "done signing in private sign-in handoff finish",
  },
  {
    code: "H05",
    name: "Handed back screen",
    description:
      "Confirms that the agent can continue after you finish signing in. The title says whether the sign-in was verified.",
    adjustments: [
      ["Taking control again", "The only button, and filled; it could be a quiet link."],
      ["Closing", "You close the tab yourself; a button could do it."],
      ["Success mark", "Only the badge is green; a large tick could confirm it."],
    ],
    keywords: "sign-in verified success finished close tab",
  },
  {
    code: "H06",
    name: "Open elsewhere screen",
    description: "Shown by a sign-in link while its private browser is already open in another tab.",
    adjustments: [
      ["Moving", "You have to find the other tab; a button could bring the browser here."],
      ["When it ends", "The page follows by itself; it could say so."],
    ],
    keywords: "another tab duplicate locked busy",
  },
  {
    code: "H07",
    name: "Reload prompt",
    description:
      "Replaces the page when your identity provider's sign-in no longer works. Reload takes you through it again.",
    adjustments: [
      ["Placement", "The reason is in the banner and the button far below; they could be together."],
      ["Reloading", "You press the button; it could happen by itself."],
    ],
    keywords: "session ended signed out reconnect identity provider",
  },

  {
    code: "A01",
    name: "Activity heading",
    description: "Names whose activity is listed, and holds the Show filter and Refresh.",
    adjustments: [
      ["Refreshing", "You press Refresh; new events could appear by themselves."],
      ["Filter", "By type only; it could also filter by session or outcome."],
    ],
    keywords: "audit log history title filter refresh",
  },
  {
    code: "A02",
    name: "Activity filter",
    description: "The Show menu, which limits the list to sign-in, session or access history.",
    adjustments: [
      ["Form", "A menu; it could be tabs that are always visible."],
      ["Choices", "Four; failures could have their own."],
    ],
    keywords: "category type dropdown select show",
  },
  {
    code: "A03",
    name: "Activity entry",
    description:
      "One recorded event: its time, what happened, who did it to which session, and the reason when there is one.",
    adjustments: [
      ["Form", "A box for each event; it could be a table with one line each."],
      ["Grouping", "One continuous list; it could have a heading for each day."],
      ["Session", "Named by its ID; it could be a link with the session's name."],
    ],
    keywords: "event row audit log item",
  },
  {
    code: "A04",
    name: "Outcome badge",
    description:
      "How an event ended. Green is success, amber asks for a sign-in, red was denied or failed and gray had no picture to return.",
    adjustments: [
      ["Successes", "They have a badge as well; only problems could."],
      ["Placement", "At the far edge; it could come before the event's name."],
    ],
    keywords: "succeeded denied failed verified result tag",
  },
  {
    code: "A05",
    name: "Repeat count",
    description: "Sums up identical requests made within a minute, with the time of the last one.",
    adjustments: [
      ["Placement", "A line of its own; it could follow the event's name as a number."],
      ["Period", "Requests within a minute are joined; a longer stretch could be."],
    ],
    keywords: "requests grouped collapsed times last at",
  },
  {
    code: "A06",
    name: "Older activity button",
    description: "Adds the next page of events to the end of the list. It disappears when there are no more.",
    adjustments: [
      ["Loading", "On a click; it could happen while you scroll."],
      ["Width", "As wide as the list; it could be as wide as its text."],
    ],
    keywords: "load more pagination previous history",
  },
  {
    code: "A07",
    name: "No activity",
    description: "Shown when the chosen type has no events, with a button that shows every type again.",
    adjustments: [
      ["Placement", "At the left; it could be centered like the empty session list."],
      ["Way back", "A button; the filter above could be enough."],
    ],
    keywords: "empty nothing recorded none blank",
  },
  {
    code: "A08",
    name: "Activity error",
    description: "Shown above the events when they can't be loaded. Try again repeats the request.",
    adjustments: [
      ["Button", "A row of its own as wide as the message; it could sit beside the text."],
      ["Earlier events", "A failed refresh clears the list; it could keep them."],
    ],
    keywords: "failed unavailable retry alert",
  },

  {
    code: "M01",
    name: "Loading spinner",
    description: "The turning ring that marks every wait in the application.",
    adjustments: [
      ["Speed", "A quick, even turn; it could be calmer."],
      ["Form", "A ring with a gap; it could be a moving bar."],
    ],
    keywords: "animation rotate progress busy loader",
    clip: true,
  },
  {
    code: "M02",
    name: "Sheet slide",
    description: "The open tabs sheet and the option picker rise from the bottom edge while the page behind them dims.",
    adjustments: [
      ["Speed", "Quick; it could be slower or follow the finger."],
      ["Background", "It darkens and blurs; it could only darken."],
      ["Closing", "A button or a tap outside; a downward swipe could do it."],
    ],
    keywords: "animation drawer transition bottom rise overlay backdrop",
    clip: true,
  },
];
