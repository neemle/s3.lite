// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { DEFAULT_LINK_SECONDS, ShareExpiry } from './share-expiry';

describe('ShareExpiry', () => {
  it('reads seconds, minutes and hours, alone or together', () => {
    expect(ShareExpiry.seconds('3600s')).toBe(3600);
    expect(ShareExpiry.seconds('90m')).toBe(5400);
    expect(ShareExpiry.seconds('1h30m15s')).toBe(5415);
    expect(ShareExpiry.seconds('168h')).toBe(604800);
  });

  it('is one day when no time is named', () => {
    expect(ShareExpiry.seconds(undefined)).toBe(DEFAULT_LINK_SECONDS);
    expect(ShareExpiry.seconds('')).toBe(DEFAULT_LINK_SECONDS);
  });

  it('refuses nothing, more than seven days and what is not a duration', () => {
    for (const text of ['0s', '169h', '604801s', '7d', 'soon', '5']) {
      expect(() => ShareExpiry.seconds(text)).toThrowError(expect.objectContaining({ status: 400, message: expect.stringContaining(text) }));
    }
  });
});
