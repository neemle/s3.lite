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
 * Routes of the access feature. The paths are declared in full, so the array is
 * mounted at the shell root (or under an empty path):
 *   policies                list, search, create (dialog)
 *   policies/:policy        summary, edit JSON, users, groups, delete
 *   access-keys             list, create (dialog), bulk delete
 *   access-keys/:accessKey  edit / delete one access key
 *   account                 own password change
 * Menu permission gating (canMatch) is applied by the shell for `policies` and
 * `access-keys`; each screen also gates its own actions with PermissionService.can().
 */
export const ACCESS_ROUTES: Routes = [
  {
    path: 'policies',
    title: 'Policies',
    loadComponent: () =>
      import('./policies/policy-list/policy-list').then((m) => m.PolicyList),
  },
  {
    path: 'policies/:policy',
    title: 'Policy',
    loadComponent: () =>
      import('./policies/policy-details/policy-details').then(
        (m) => m.PolicyDetails,
      ),
  },
  {
    path: 'access-keys',
    title: 'Access Keys',
    loadComponent: () =>
      import('./access-keys/access-key-list/access-key-list').then(
        (m) => m.AccessKeyList,
      ),
  },
  {
    path: 'access-keys/:accessKey',
    title: 'Access key',
    loadComponent: () =>
      import('./access-keys/access-key-details/access-key-details').then(
        (m) => m.AccessKeyDetails,
      ),
  },
  {
    path: 'account',
    title: 'Account',
    loadComponent: () =>
      import('./account/account-page/account-page').then((m) => m.AccountPage),
  },
];

export default ACCESS_ROUTES;
