// @vitest-environment node
// Pins the idle sign-out timer (CRM-T43).

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { SETTLE_MS, watchIdle, type Tabs } from "../../src/lib/idle";

/** Channels joined as a `BroadcastChannel` joins tabs: each hears the others, never itself. */
function joined(count: number) {
  const ends = Array.from({ length: count }, () => new EventTarget());
  return ends.map((end) =>
    Object.assign(end, {
      postMessage: (data: unknown) => {
        for (const other of ends)
          if (other !== end)
            other.dispatchEvent(new MessageEvent("message", { data }));
      },
    }),
  ) as unknown as (Tabs & EventTarget)[];
}

describe("watchIdle", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("fires after the quiet period", () => {
    const target = new EventTarget();
    const onIdle = vi.fn();
    watchIdle(target, 1000, onIdle);
    vi.advanceTimersByTime(999);
    expect(onIdle).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(onIdle).toHaveBeenCalledTimes(1);
  });

  it("is postponed by user activity", () => {
    const target = new EventTarget();
    const onIdle = vi.fn();
    watchIdle(target, 1000, onIdle);
    vi.advanceTimersByTime(900);
    target.dispatchEvent(new Event("keydown"));
    vi.advanceTimersByTime(900);
    expect(onIdle).not.toHaveBeenCalled();
    vi.advanceTimersByTime(100);
    expect(onIdle).toHaveBeenCalledTimes(1);
  });

  it("ignores events that are not user input", () => {
    const target = new EventTarget();
    const onIdle = vi.fn();
    watchIdle(target, 1000, onIdle);
    vi.advanceTimersByTime(900);
    target.dispatchEvent(new Event("message"));
    vi.advanceTimersByTime(100);
    expect(onIdle).toHaveBeenCalledTimes(1);
  });

  it("stops cleanly", () => {
    const target = new EventTarget();
    const onIdle = vi.fn();
    const stop = watchIdle(target, 1000, onIdle);
    stop();
    vi.advanceTimersByTime(5000);
    expect(onIdle).not.toHaveBeenCalled();
  });
});

// The tabs share one session, so a sign-out in one ends them all (A-22, CRM-T424).
describe("watchIdle across tabs", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("does not sign out a quiet tab while another is in use, then does once all are quiet", () => {
    const [a, b] = joined(2);
    const quiet = vi.fn();
    const used = vi.fn();
    const inUse = new EventTarget();
    watchIdle(new EventTarget(), 10_000, quiet, a);
    watchIdle(inUse, 10_000, used, b);
    for (let i = 0; i < 5; i++) {
      vi.advanceTimersByTime(6_000);
      inUse.dispatchEvent(new Event("keydown"));
    }
    expect(quiet).not.toHaveBeenCalled();
    vi.advanceTimersByTime(9_999);
    expect(quiet).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1 + SETTLE_MS);
    expect(quiet).toHaveBeenCalledTimes(1);
    expect(used).toHaveBeenCalledTimes(1);
  });

  it("waits a moment for word that is still on its way before signing out", () => {
    const [a, b] = joined(2);
    const onIdle = vi.fn();
    watchIdle(new EventTarget(), 10_000, onIdle, a);
    vi.advanceTimersByTime(10_000);
    b!.postMessage(Date.now() - 4_000);
    vi.advanceTimersByTime(5_999);
    expect(onIdle).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1 + SETTLE_MS);
    expect(onIdle).toHaveBeenCalledTimes(1);
  });

  it("takes no notice of a message that is not a later time, nor of one from the future", () => {
    const [a, b] = joined(2);
    const onIdle = vi.fn();
    watchIdle(new EventTarget(), 10_000, onIdle, a);
    vi.advanceTimersByTime(5_000);
    b!.postMessage("now");
    b!.postMessage(Date.now() - 6_000);
    vi.advanceTimersByTime(4_000);
    // Counted as now, at the most.
    b!.postMessage(Date.now() + 3_600_000);
    vi.advanceTimersByTime(10_000 + SETTLE_MS);
    expect(onIdle).toHaveBeenCalledTimes(1);
  });

  it("goes by the clock when the timer was held back: input after the period does not extend it", () => {
    const target = new EventTarget();
    const onIdle = vi.fn();
    watchIdle(target, 10_000, onIdle);
    // The laptop slept for an hour: the clock moved on and the timer did not.
    vi.setSystemTime(Date.now() + 3_600_000);
    target.dispatchEvent(new Event("pointerdown"));
    target.dispatchEvent(new Event("pointerdown"));
    expect(onIdle).toHaveBeenCalledTimes(1);
  });

  it("does not talk or listen once stopped", () => {
    const [a, b] = joined(2);
    const heard = vi.fn();
    b!.addEventListener("message", heard);
    const target = new EventTarget();
    const onIdle = vi.fn();
    const stop = watchIdle(target, 10_000, onIdle, a);
    expect(heard).toHaveBeenCalledTimes(1);
    stop();
    target.dispatchEvent(new Event("keydown"));
    b!.postMessage(Date.now() + 1);
    vi.advanceTimersByTime(60_000);
    expect(heard).toHaveBeenCalledTimes(1);
    expect(onIdle).not.toHaveBeenCalled();
  });
});
