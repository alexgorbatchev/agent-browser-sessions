const storageKey = "browser-sessions.scroll";

function positions(): Record<string, number> {
  try {
    return JSON.parse(sessionStorage.getItem(storageKey) ?? "{}") ?? {};
  } catch {
    return {};
  }
}
function remember(view: string, top: number) {
  try {
    sessionStorage.setItem(storageKey, JSON.stringify({ ...positions(), [view]: top }));
  } catch {
    /* Storage can be disabled. The view then opens at the top. */
  }
}

// Returns a view to where the reader left it. Previews load after the first paint and change the page height,
// so keep moving towards the saved position until it is reachable, the reader takes over or loading should be done.
export function keepScroll(view: string) {
  const target = positions()[view] ?? 0;
  let restoring = target > 0;
  let deadline: number | undefined;
  const restore = () => {
    if (restoring) window.scrollTo(0, target);
  };
  const observer = new ResizeObserver(restore);
  const finish = () => {
    restoring = false;
    observer.disconnect();
    window.clearTimeout(deadline);
  };
  const save = () => {
    if (!restoring) remember(view, window.scrollY);
  };
  history.scrollRestoration = "manual";
  window.scrollTo(0, target);
  if (restoring) {
    observer.observe(document.body);
    deadline = window.setTimeout(finish, 3000);
  }
  const takeover = ["wheel", "touchstart", "pointerdown", "keydown"];
  for (const type of takeover) window.addEventListener(type, finish, { passive: true });
  window.addEventListener("scroll", save, { passive: true });
  return () => {
    finish();
    for (const type of takeover) window.removeEventListener(type, finish);
    window.removeEventListener("scroll", save);
  };
}
