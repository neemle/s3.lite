// This file is part of MinIO Console Server
// Copyright (c) 2023 MinIO, Inc.
//
// This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty
// of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.
// You should have received a copy of the GNU Affero General Public License along with this program. If not, see
// <http://www.gnu.org/licenses/>.
//
// Modified (AGPL-3.0 section 5(a)): ported from React to Angular and adapted to the s3.lite server by the s3.lite authors,
// last changed 2026-11-21.
// SPDX-License-Identifier: AGPL-3.0-or-later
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
