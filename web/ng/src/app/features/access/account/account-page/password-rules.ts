export const MIN_PASSWORD_LENGTH = 8;

/** Why the new password cannot be used, or null. Nothing is reported while fields are empty. */
export function passwordError(
  replacement: string,
  confirmation: string,
): string | null {
  if (replacement !== '' && replacement.length < MIN_PASSWORD_LENGTH) {
    return `Passwords must be at least ${MIN_PASSWORD_LENGTH} characters long`;
  }
  if (confirmation !== '' && replacement !== confirmation) {
    return "New passwords don't match";
  }
  return null;
}
