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
import { Signal, inject } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { ActivatedRoute, ParamMap } from '@angular/router';
import { combineLatest, map } from 'rxjs';

const BUCKET_PARAM = 'bucket';

/** The route and all its ancestors, nearest first. */
function routeChain(route: ActivatedRoute): ActivatedRoute[] {
  const chain: ActivatedRoute[] = [];
  for (let r: ActivatedRoute | null = route; r; r = r.parent) {
    chain.push(r);
  }
  return chain;
}

function firstBucket(maps: readonly ParamMap[]): string {
  return maps.find((m) => m.has(BUCKET_PARAM))?.get(BUCKET_PARAM) ?? '';
}

/**
 * Name of the bucket of the enclosing `buckets/:bucket` route. Works without
 * `paramsInheritanceStrategy: 'always'` by looking through the parent route chain.
 * Call in an injection context (field initializer).
 */
export function injectBucketName(): Signal<string> {
  const chain = routeChain(inject(ActivatedRoute));
  const initialValue = firstBucket(chain.map((r) => r.snapshot.paramMap));
  return toSignal(
    combineLatest(chain.map((r) => r.paramMap)).pipe(map(firstBucket)),
    { initialValue },
  );
}
