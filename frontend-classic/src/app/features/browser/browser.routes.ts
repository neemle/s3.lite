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
import { canCreateBucket } from './browser-permissions';
import { folderPathMatcher, prefixRedirect } from './prefix-redirect';

/**
 * Routes under the shell route `browser` (the end-user object browser, landing page after login):
 *
 *   browser                          buckets the user may browse (+ create-bucket button)
 *   browser/add-bucket               the list with the shared create-bucket dialog open
 *   browser/:bucket                  object browser (features/objects, OBJECTS_ROUTES)
 *   browser/:bucket/details          object details panel, `?key=<key>[&versionId=<id>]`
 *   browser/:bucket/<folder>/...     React-style folder URL; redirected to `browser/:bucket?prefix=<folder>/`
 */
export const BROWSER_ROUTES: Routes = [
  {
    path: '',
    title: 'Object Browser',
    loadComponent: () =>
      import('./bucket-browser-list/bucket-browser-list').then(
        (m) => m.BucketBrowserList,
      ),
    children: [
      {
        path: 'add-bucket',
        canMatch: [canCreateBucket],
        loadComponent: () =>
          import('./add-bucket-launcher/add-bucket-launcher').then(
            (m) => m.AddBucketLauncher,
          ),
      },
    ],
  },
  {
    // Declares `` and `details` itself; a folder path below the bucket does not match it and
    // falls through to the folder route below.
    path: ':bucket',
    loadChildren: () => import('../objects/objects.routes'),
  },
  { matcher: folderPathMatcher, redirectTo: prefixRedirect },
];

export default BROWSER_ROUTES;
