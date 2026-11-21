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
import { CanMatchFn, Route } from '@angular/router';
import { SessionStore } from '../auth/session-store';
import { PermissionService } from './permission.service';
import { CONSOLE_UI_RESOURCE } from './scopes';

/** Route data read by permissionMatch: UI scopes of which at least one must be held. */
export interface PermissionRouteData {
  readonly scopes?: readonly string[];
}

/**
 * Route does not match (so the wildcard 404 route takes over) without the required UI scopes. Route
 * matching runs before the shell's session guard, so a cold page load (deep link, reload) has to wait
 * for the session here: its permissions are what is being checked.
 */
export const permissionMatch: CanMatchFn = async (route: Route) => {
  const scopes = (route.data as PermissionRouteData | undefined)?.scopes;
  if (!scopes?.length) {
    return true;
  }
  const session = inject(SessionStore);
  const permissions = inject(PermissionService);
  await session.load();
  return permissions.has(CONSOLE_UI_RESOURCE, scopes);
};
