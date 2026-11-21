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
 * Object details side panel. The object browser mounts this array under its `details` child path:
 *
 *   { path: 'details', loadChildren: () => import('../object-details/object-details.routes') }
 *
 * Inputs are read from the router, not from component inputs:
 *   bucket     route param `bucket` of any ancestor route (e.g. `buckets/:bucket/...`)
 *   key        query param, the full object key
 *   versionId  query param, optional; absent means the latest version
 * Closing the panel navigates one level above the route that hosts these children and drops
 * `key` and `versionId` from the query string.
 */
const OBJECT_DETAILS_ROUTES: Routes = [
  {
    path: '',
    title: 'Object details',
    loadComponent: () =>
      import('./object-details-panel/object-details-panel').then(
        (m) => m.ObjectDetailsPanel,
      ),
  },
];

export default OBJECT_DETAILS_ROUTES;
export { OBJECT_DETAILS_ROUTES };
