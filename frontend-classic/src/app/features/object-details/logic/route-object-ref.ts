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
import { combineLatest, distinctUntilChanged, map } from 'rxjs';
import { EMPTY_REF, ObjectRef } from '../object-details.types';

function bucketFrom(chain: readonly ParamMap[], query: ParamMap): string {
  const fromRoutes = [...chain]
    .reverse()
    .find((params) => params.has('bucket'));
  return fromRoutes?.get('bucket') ?? query.get('bucket') ?? '';
}

function toRef(maps: readonly ParamMap[]): ObjectRef {
  const query = maps[maps.length - 1];
  return {
    bucket: bucketFrom(maps.slice(0, -1), query),
    key: query.get('key') ?? '',
    versionId: query.get('versionId') ?? '',
  };
}

function sameRef(a: ObjectRef, b: ObjectRef): boolean {
  return (
    a.bucket === b.bucket && a.key === b.key && a.versionId === b.versionId
  );
}

/**
 * The object the panel is about: `bucket` from the nearest route ancestor that declares it,
 * `key` and `versionId` from the query string. Call in an injection context.
 */
export function injectObjectRef(): Signal<ObjectRef> {
  const route = inject(ActivatedRoute);
  const sources = [
    ...route.pathFromRoot.map((r) => r.paramMap),
    route.queryParamMap,
  ];
  const ref$ = combineLatest(sources).pipe(
    map(toRef),
    distinctUntilChanged(sameRef),
  );
  return toSignal(ref$, { initialValue: EMPTY_REF });
}
