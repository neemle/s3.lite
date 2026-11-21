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
 * Routes under the shell route `buckets`:
 *   buckets                          bucket list
 *   buckets/:bucket/summary          Summary tab (this feature)
 *   buckets/:bucket/access           Access tab (this feature)
 *   buckets/:bucket/objects/...      Objects tab (features/objects, OBJECTS_ROUTES)
 *   buckets/:bucket/events|replication|lifecycle   (features/bucket-admin, BUCKET_ADMIN_ROUTES)
 */
export const BUCKETS_ROUTES: Routes = [
  {
    path: '',
    pathMatch: 'full',
    title: 'Buckets',
    loadComponent: () =>
      import('./bucket-list/bucket-list').then((m) => m.BucketList),
  },
  {
    path: ':bucket',
    loadComponent: () =>
      import('./bucket-details/bucket-details').then((m) => m.BucketDetails),
    children: [
      { path: '', pathMatch: 'full', redirectTo: 'summary' },
      {
        path: 'summary',
        title: 'Bucket summary',
        loadComponent: () =>
          import('./bucket-summary/bucket-summary').then(
            (m) => m.BucketSummary,
          ),
      },
      {
        path: 'objects',
        loadChildren: () => import('../objects/objects.routes'),
      },
      {
        path: 'access',
        title: 'Bucket access',
        loadComponent: () =>
          import('./bucket-access/bucket-access').then((m) => m.BucketAccess),
      },
      {
        // Declares the paths `events`, `replication` and `lifecycle` itself.
        path: '',
        loadChildren: () => import('../bucket-admin/bucket-admin.routes'),
      },
    ],
  },
];

export default BUCKETS_ROUTES;
