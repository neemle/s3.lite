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
import { Signal, signal } from '@angular/core';
import { ApiFailure, toApiFailure } from '../core/http/api-failure';

/** Server-state of one list: items, loading flag and the last failure. */
export interface ListState<T> {
  readonly items: Signal<readonly T[]>;
  readonly loading: Signal<boolean>;
  readonly error: Signal<ApiFailure | null>;
  /** Runs the fetch; a result that arrives after a newer load started is dropped. */
  load(fetch: () => Promise<readonly T[]>): Promise<void>;
  clear(): void;
}

export function listState<T>(): ListState<T> {
  const items = signal<readonly T[]>([]);
  const loading = signal(false);
  const error = signal<ApiFailure | null>(null);
  let generation = 0;

  async function load(fetch: () => Promise<readonly T[]>): Promise<void> {
    const mine = ++generation;
    loading.set(true);
    error.set(null);
    try {
      const result = await fetch();
      if (mine === generation) {
        items.set(result);
      }
    } catch (failure) {
      if (mine === generation) {
        items.set([]);
        error.set(toApiFailure(failure));
      }
    } finally {
      if (mine === generation) {
        loading.set(false);
      }
    }
  }

  function clear(): void {
    generation++;
    items.set([]);
    error.set(null);
    loading.set(false);
  }

  return {
    items: items.asReadonly(),
    loading: loading.asReadonly(),
    error: error.asReadonly(),
    load,
    clear,
  };
}
