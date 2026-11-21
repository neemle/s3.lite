// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { MAX_LINK_SECONDS } from '../signing/s3-object-api';
import { ApiError } from '../signing/signed-http';

const UNIT_SECONDS: Record<string, number> = { h: 3600, m: 60, s: 1 };

/** How long a share link of the console lives when the caller names no time: one day. */
export const DEFAULT_LINK_SECONDS = 24 * 3600;

/** The validity of a share link, written as the console API writes durations (`3600s`, `90m`, `1h30m`). */
export class ShareExpiry {
  /** The number of seconds; nothing means one day. A time that is zero, above seven days or not a duration is refused. */
  static seconds(text: string | undefined): number {
    if (!text) {
      return DEFAULT_LINK_SECONDS;
    }
    const parts = /^(\d+[hms])+$/.test(text) ? [...text.matchAll(/(\d+)([hms])/g)] : [];
    const seconds = parts.reduce((total, [, count, unit]) => total + Number(count) * UNIT_SECONDS[unit], 0);
    if (seconds < 1 || seconds > MAX_LINK_SECONDS) {
      throw new ApiError(400, `A share link lives between 1 second and 7 days, not ${text}`);
    }
    return seconds;
  }
}
