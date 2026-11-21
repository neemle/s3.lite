const ALPHABET = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789';

/** A random password of letters and digits that cannot be mistaken for one another (no 0 and O, no 1 and l). */
export function generateSecret(length = 24): string {
  const values = new Uint32Array(length);
  crypto.getRandomValues(values);
  // Rejecting values past the last full multiple of the alphabet keeps every letter equally likely.
  const limit = Math.floor(0x100000000 / ALPHABET.length) * ALPHABET.length;
  let text = '';
  for (let index = 0; index < length; index++) {
    let value = values[index];
    while (value >= limit) {
      value = crypto.getRandomValues(new Uint32Array(1))[0];
    }
    text += ALPHABET[value % ALPHABET.length];
  }
  return text;
}
