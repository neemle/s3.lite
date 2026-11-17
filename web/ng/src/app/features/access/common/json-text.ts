/** Why the text is not a JSON object, or null when it is one. */
export function jsonError(text: string): string | null {
  if (text.trim() === '') {
    return 'The policy cannot be empty.';
  }
  try {
    const parsed: unknown = JSON.parse(text);
    const isObject =
      typeof parsed === 'object' && parsed !== null && !Array.isArray(parsed);
    return isObject ? null : 'The policy must be a JSON object.';
  } catch (failure) {
    return failure instanceof Error ? failure.message : 'Invalid JSON.';
  }
}

/** Re-indents valid JSON with four spaces; any other text is returned untouched. */
export function prettyJson(text: string): string {
  try {
    return JSON.stringify(JSON.parse(text), null, 4);
  } catch {
    return text;
  }
}

export const EMPTY_POLICY = prettyJson(
  '{"Version":"2012-10-17","Statement":[]}',
);
