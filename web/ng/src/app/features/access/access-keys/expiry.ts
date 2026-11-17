const NO_EXPIRY_YEAR = 1971;

/** The server reports "no expiry" as the Unix epoch (or nothing at all). */
function parse(iso: string | undefined): Date | null {
  if (!iso) {
    return null;
  }
  const date = new Date(iso);
  const valid = !Number.isNaN(date.getTime());
  return valid && date.getUTCFullYear() >= NO_EXPIRY_YEAR ? date : null;
}

function two(value: number): string {
  return String(value).padStart(2, '0');
}

/** Table text for an expiry: UTC timestamp or "No expiry". */
export function formatExpiry(iso: string | undefined): string {
  const date = parse(iso);
  if (!date) {
    return 'No expiry';
  }
  const day = `${date.getUTCFullYear()}-${two(date.getUTCMonth() + 1)}-${two(date.getUTCDate())}`;
  return `${day} ${two(date.getUTCHours())}:${two(date.getUTCMinutes())} UTC`;
}

/** Value for `<input type="datetime-local">` (local time, minutes) or '' for no expiry. */
export function toLocalInput(iso: string | undefined): string {
  const date = parse(iso);
  if (!date) {
    return '';
  }
  const day = `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
  return `${day}T${two(date.getHours())}:${two(date.getMinutes())}`;
}

/** ISO instant for a `datetime-local` value, or undefined when it is empty or invalid. */
export function fromLocalInput(value: string): string | undefined {
  if (!value) {
    return undefined;
  }
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? undefined : date.toISOString();
}
