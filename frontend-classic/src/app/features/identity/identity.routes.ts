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
import { Routes } from '@angular/router';

/**
 * Identity routes (users and groups). Child paths are relative to the `identity` segment:
 *
 *   users            user list
 *   users/add        create a user
 *   users/:user      user details (groups, service accounts, policies)
 *   groups           group list
 *   groups/add       create a group
 *   groups/:group    group details (members, policies)
 *
 * `users/add` and `groups/add` are declared before the `:param` routes so they win.
 * Not owned here: `users/new-user-sa/:user` (create an access key for a user).
 */
export const IDENTITY_ROUTES: Routes = [
  { path: '', pathMatch: 'full', redirectTo: 'users' },
  {
    path: 'users',
    pathMatch: 'full',
    title: 'Users',
    loadComponent: () =>
      import('./users/user-list/user-list').then((m) => m.UserList),
  },
  {
    path: 'users/add',
    title: 'Create user',
    loadComponent: () =>
      import('./users/user-add/user-add').then((m) => m.UserAdd),
  },
  {
    path: 'users/:user',
    title: 'User',
    loadComponent: () =>
      import('./users/user-details/user-details').then((m) => m.UserDetails),
  },
  {
    path: 'groups',
    pathMatch: 'full',
    title: 'Groups',
    loadComponent: () =>
      import('./groups/group-list/group-list').then((m) => m.GroupList),
  },
  {
    path: 'groups/add',
    title: 'Create group',
    loadComponent: () =>
      import('./groups/group-add/group-add').then((m) => m.GroupAdd),
  },
  {
    path: 'groups/:group',
    title: 'Group',
    loadComponent: () =>
      import('./groups/group-details/group-details').then(
        (m) => m.GroupDetails,
      ),
  },
];

export default IDENTITY_ROUTES;
