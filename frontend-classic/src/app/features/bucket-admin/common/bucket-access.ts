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
import { Signal, computed, inject } from '@angular/core';
import { PermissionService } from '../../../core/permissions/permission.service';
import { CONSOLE_UI_RESOURCE } from '../../../core/permissions/scopes';
import { ScopeSpec } from './bucket-scopes';

/**
 * Reactive permission check on the bucket resource. Actions of the admin API (`admin:`) are not tied to a bucket: the session
 * lists them under the console key only, so they are asked there.
 */
export function bucketCan(
  bucket: Signal<string>,
  spec: ScopeSpec,
): Signal<boolean> {
  const permissions = inject(PermissionService);
  const admin = spec.scopes.filter((scope) => scope.startsWith('admin:'));
  const others = spec.scopes.filter((scope) => !scope.startsWith('admin:'));
  const options = { matchAll: spec.matchAll };
  return computed(() => {
    const onBucket = permissions.has(bucket(), others, options);
    const onConsole = permissions.has(CONSOLE_UI_RESOURCE, admin, options);
    if (others.length === 0) {
      return onConsole;
    }
    if (admin.length === 0) {
      return onBucket;
    }
    return spec.matchAll ? onBucket && onConsole : onBucket || onConsole;
  });
}

/** Reactive permission check on the console UI resource (links to other pages). */
export function consoleCan(spec: ScopeSpec): Signal<boolean> {
  const permissions = inject(PermissionService);
  return computed(() =>
    permissions.has(CONSOLE_UI_RESOURCE, spec.scopes, {
      matchAll: spec.matchAll,
    }),
  );
}
