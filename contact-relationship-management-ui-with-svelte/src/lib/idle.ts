// Idle sign-out timer (CRM-T43, CRM-T424). Browser-side: resets on real user input, here or in
// another tab of the same session, and calls `onIdle` once the quiet period passes. Kept
// framework-free so vitest can drive it with fake timers.

/** Events that count as a person using the page (polling does not). */
export const ACTIVITY_EVENTS = [
  "pointerdown",
  "keydown",
  "scroll",
  "touchstart",
] as const;

/** The other tabs: a `BroadcastChannel`, or a stand-in for tests. */
export type Tabs = Pick<
  BroadcastChannel,
  "postMessage" | "addEventListener" | "removeEventListener"
>;

/** Tell the other tabs of activity at most this often. */
const TELL_EVERY_MS = 1_000;
/** How long a tab that is about to sign out waits for word from the others still on its way. */
export const SETTLE_MS = 1_000;

/**
 * Start watching `target` for activity. Returns a stop function.
 *
 * `onIdle` fires at most once, when `timeoutMs` have passed on the clock since the last activity in
 * this tab or, given `tabs`, in any of them. The clock decides, not the timer: a timer that was held
 * back (a sleeping laptop, a frozen tab) is checked when it runs, and input after the period has
 * already passed does not extend it.
 */
export function watchIdle(
  target: Pick<EventTarget, "addEventListener" | "removeEventListener">,
  timeoutMs: number,
  onIdle: () => void,
  tabs?: Tabs,
): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let last = Date.now();
  let told = -Infinity;
  let settling = false;
  let done = false;

  const wait = (ms: number) => {
    clearTimeout(timer);
    timer = setTimeout(check, ms);
  };
  const left = () => {
    const now = Date.now();
    // A clock set back must not leave the last activity in the future.
    last = Math.min(last, now);
    return timeoutMs - (now - last);
  };
  function check() {
    const ms = left();
    if (ms > 0) {
      settling = false;
      wait(ms);
    } else if (tabs && !settling) {
      settling = true;
      wait(SETTLE_MS);
    } else {
      done = true;
      onIdle();
    }
  }
  const tell = () => {
    if (!tabs || last - told < TELL_EVERY_MS) return;
    told = last;
    tabs.postMessage(last);
  };
  const active = () => {
    if (done || settling) return;
    if (left() <= 0) return check();
    last = Date.now();
    wait(timeoutMs);
    tell();
  };
  const heard = (event: MessageEvent) => {
    if (done || typeof event.data !== "number" || !(event.data > last)) return;
    last = event.data;
    if (left() > 0) check();
  };

  for (const name of ACTIVITY_EVENTS)
    target.addEventListener(name, active, { passive: true });
  tabs?.addEventListener("message", heard);
  wait(timeoutMs);
  tell();
  return () => {
    done = true;
    clearTimeout(timer);
    for (const name of ACTIVITY_EVENTS)
      target.removeEventListener(name, active);
    tabs?.removeEventListener("message", heard);
  };
}
