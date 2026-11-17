const DAY_MS = 24 * 60 * 60 * 1000;

function pad(value: number): string {
  return String(value).padStart(2, '0');
}

/** yyyy-mm-dd in local time, the format of <input type="date">. */
export function toDayString(date: Date): string {
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

export function dateInputValue(iso: string | undefined): string {
  const date = iso ? new Date(iso) : null;
  return date && !Number.isNaN(date.getTime()) ? toDayString(date) : '';
}

export function tomorrow(now = Date.now()): string {
  return toDayString(new Date(now + DAY_MS));
}

/** The retention date must be a real day that is still ahead of us. */
export function isFutureDay(value: string, now = Date.now()): boolean {
  return (
    /^\d{4}-\d{2}-\d{2}$/.test(value) && value >= toDayString(new Date(now))
  );
}
