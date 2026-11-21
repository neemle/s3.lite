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
 * Bucket administration tabs. Mount as the children of `buckets/:bucket`; every component reads the
 * `bucket` param through the parent route chain (see common/bucket-route.ts).
 *
 *   events       notification subscriptions
 *   replication  replication rules
 *   lifecycle    ILM rules (stub: swagger.yml has no lifecycle/tier operations)
 *   (the `access` tab is owned by features/buckets; access-audit components are kept for reuse)
 *   prefix       anonymous access rules per prefix (React tab `prefix`)
 */
const BUCKET_ADMIN_ROUTES: Routes = [
  {
    path: 'events',
    title: 'Events',
    loadComponent: () =>
      import('./events/events-tab/events-tab').then((m) => m.EventsTab),
  },
  {
    path: 'replication',
    title: 'Replication',
    loadComponent: () =>
      import('./replication/replication-tab/replication-tab').then(
        (m) => m.ReplicationTab,
      ),
  },
  {
    path: 'lifecycle',
    title: 'Lifecycle',
    loadComponent: () =>
      import('./lifecycle/lifecycle-tab/lifecycle-tab').then(
        (m) => m.LifecycleTab,
      ),
  },
  {
    path: 'prefix',
    title: 'Anonymous access',
    loadComponent: () =>
      import('./access-rules/access-rules-tab/access-rules-tab').then(
        (m) => m.AccessRulesTab,
      ),
  },
];

export default BUCKET_ADMIN_ROUTES;
