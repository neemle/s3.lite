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
import { ApiFailure, toApiFailure } from '../../../core/http/api-failure';

/** Server state of one independently loaded value: data, loading flag and last failure. */
export interface Section<T> {
  readonly value: Signal<T | null>;
  readonly loading: Signal<boolean>;
  readonly error: Signal<ApiFailure | null>;
  load(fetch: () => Promise<T>): Promise<void>;
}

export function section<T>(): Section<T> {
  const value = signal<T | null>(null);
  const loading = signal(false);
  const error = signal<ApiFailure | null>(null);

  async function load(fetch: () => Promise<T>): Promise<void> {
    loading.set(true);
    error.set(null);
    try {
      value.set(await fetch());
    } catch (failure) {
      value.set(null);
      error.set(toApiFailure(failure));
    } finally {
      loading.set(false);
    }
  }

  return {
    value: value.asReadonly(),
    loading: loading.asReadonly(),
    error: error.asReadonly(),
    load,
  };
}
