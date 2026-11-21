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
import { inject } from '@angular/core';
import {
  RedirectFunction,
  Router,
  UrlMatchResult,
  UrlSegment,
  UrlTree,
} from '@angular/router';

/** Matches a bucket followed by at least one folder segment: `a-bucket/photos/2024`. */
export function folderPathMatcher(
  segments: UrlSegment[],
): UrlMatchResult | null {
  return segments.length >= 2 ? { consumed: segments } : null;
}

/**
 * `/browser/:bucket/a/b` (the React folder URL) -> `/browser/:bucket?prefix=a/b/`, the contract of
 * the objects feature. Other query parameters (`versions`, ...) are kept. Expects the segments
 * consumed by `folderPathMatcher`: the bucket first, then the folders.
 */
export const prefixRedirect: RedirectFunction = (route): UrlTree => {
  const [bucket = '', ...folders] = route.url.map((segment) => segment.path);
  const parts = folders.filter(Boolean);
  const prefix = parts.length > 0 ? `${parts.join('/')}/` : null;
  return inject(Router).createUrlTree(['/browser', bucket], {
    queryParams: { ...route.queryParams, prefix },
  });
};
