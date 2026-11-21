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
import { Injectable, inject } from '@angular/core';
import { SessionStore } from '../auth/session-store';
import { MatchOptions, hasPermission } from './grants';
import { CONSOLE_UI_RESOURCE } from './scopes';

/** Reads the session permission map. Call inside computed()/templates to stay reactive. */
@Injectable({ providedIn: 'root' })
export class PermissionService {
  private readonly session = inject(SessionStore);

  /** Does the user hold the scopes (any, or all with matchAll) on the resource? */
  has(
    resource: string | readonly string[] | undefined,
    scopes: readonly string[],
    options?: MatchOptions,
  ): boolean {
    return hasPermission(this.session.permissions(), resource, scopes, options);
  }

  /** Single action on a resource; the resource defaults to the console UI key. */
  can(
    action: string,
    resource: string | readonly string[] = CONSOLE_UI_RESOURCE,
  ): boolean {
    return this.has(resource, [action]);
  }
}
