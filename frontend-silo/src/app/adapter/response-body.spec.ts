// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { bodyFor } from './response-body';

describe('bodyFor', () => {
  it('passes the value for json and gives null for nothing', () => {
    expect(bodyFor('json', { a: 1 })).toEqual({ a: 1 });
    expect(bodyFor('json', undefined)).toBeNull();
  });

  it('gives text: a string as it is, anything else as JSON, nothing as empty', () => {
    expect(bodyFor('text', 'plain')).toBe('plain');
    expect(bodyFor('text', { a: 1 })).toBe('{"a":1}');
    expect(bodyFor('text', undefined)).toBe('');
    expect(bodyFor('text', null)).toBe('');
  });

  it('gives a blob: a blob as it is, anything else as the bytes of its text', async () => {
    const blob = new Blob(['x']);
    expect(bodyFor('blob', blob)).toBe(blob);
    expect(await (bodyFor('blob', { a: 1 }) as Blob).text()).toBe('{"a":1}');
  });

  it('gives the bytes of the text for an array buffer', () => {
    const buffer = bodyFor('arraybuffer', 'ab') as ArrayBuffer;
    expect([...new Uint8Array(buffer)]).toEqual([97, 98]);
  });
});
