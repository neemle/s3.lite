export interface Duration {
  readonly days: number;
  readonly hours: number;
  readonly minutes: number;
}

const MINUTE = 60;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const DEFAULT_DAYS = 7;

export function toSeconds(duration: Duration): number {
  return (
    duration.days * DAY + duration.hours * HOUR + duration.minutes * MINUTE
  );
}

export function fromSeconds(total: number): Duration {
  return {
    days: Math.floor(total / DAY),
    hours: Math.floor((total % DAY) / HOUR),
    minutes: Math.floor((total % HOUR) / MINUTE),
  };
}

/** Seven days, or the server maximum when that is shorter. */
export function defaultDuration(maxSeconds: number): Duration {
  return fromSeconds(Math.min(DEFAULT_DAYS * DAY, maxSeconds));
}

/** "7 days, 2 hours" for a number of seconds. */
export function describeDuration(total: number): string {
  const { days, hours, minutes } = fromSeconds(total);
  const parts = [
    [days, 'day'],
    [hours, 'hour'],
    [minutes, 'minute'],
  ] as const;
  const text = parts
    .filter(([count]) => count > 0)
    .map(([count, word]) => `${count} ${word}${count === 1 ? '' : 's'}`);
  return text.length > 0 ? text.join(', ') : `${total} seconds`;
}
