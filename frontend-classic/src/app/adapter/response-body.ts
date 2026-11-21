// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.

export type ResponseKind = 'json' | 'text' | 'blob' | 'arraybuffer';

function asText(value: unknown): string {
  if (value === undefined || value === null) {
    return '';
  }
  return typeof value === 'string' ? value : JSON.stringify(value);
}

/** The reply of a handler in the form the generated client asked for (`responseType` of its request). */
export function bodyFor(kind: ResponseKind, value: unknown): unknown {
  switch (kind) {
    case 'text':
      return asText(value);
    case 'blob':
      return value instanceof Blob ? value : new Blob([asText(value)]);
    case 'arraybuffer':
      return new TextEncoder().encode(asText(value)).buffer;
    default:
      return value ?? null;
  }
}
