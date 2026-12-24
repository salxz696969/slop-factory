/** Without a key, click or mouse move for this long, the owner is away. */
export const IDLE_MS = 5 * 60_000;
/** A long stay is written in pieces, so a crash loses little. */
const PIECE_MS = 5 * 60_000;

type Stretch<Place> = { readonly place: Place; readonly start: number; readonly end: number };

/**
 * Measures how long the owner stays in one place. It has no timer: it only acts when something
 * happens, so it costs nothing while nothing does, and a night with the laptop asleep is idle time.
 */
export function createActivityClock<Place>(output: {
  readonly stretch: (stretch: Stretch<Place>) => void;
  readonly idle: (start: number, end: number) => void;
}) {
  let place: { readonly key: string; readonly value: Place } | null = null;
  let start = 0;
  let lastInput = 0;
  let inWindow = false;

  const close = (now: number) => {
    const end = Math.min(now, lastInput + IDLE_MS);
    if (inWindow && place && end > start) output.stretch({ place: place.value, start, end });
    start = now;
  };

  return {
    setPlace(value: Place, now: number) {
      const key = JSON.stringify(value);
      if (key === place?.key) return;
      close(now);
      place = { key, value };
    },
    input(now: number) {
      if (!inWindow) return;
      if (now - lastInput > IDLE_MS) {
        close(now);
        output.idle(lastInput, now);
      } else if (now - start > PIECE_MS) {
        close(now);
      }
      lastInput = now;
    },
    enter(now: number) {
      if (inWindow) return;
      inWindow = true;
      start = now;
      lastInput = now;
    },
    leave(now: number) {
      close(now);
      inWindow = false;
    },
  };
}
