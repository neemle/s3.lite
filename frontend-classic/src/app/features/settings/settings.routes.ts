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
 * Routes of the shell menu leaf `settings/configurations` (mounted through `featureRoutes`).
 * Paths are relative to it:
 *
 *   settings/configurations              redirects to `region`
 *   settings/configurations/:subsystem   one tab: region, compression, api, heal, scanner, etcd,
 *                                        logger_webhook, audit_webhook or audit_kafka
 *
 * `settings/event-destinations` is a separate menu leaf and is not part of this feature.
 */
export const SETTINGS_ROUTES: Routes = [
  {
    path: '',
    loadComponent: () =>
      import('./settings-page/settings-page').then((m) => m.SettingsPage),
    children: [
      { path: '', pathMatch: 'full', redirectTo: 'region' },
      {
        path: ':subsystem',
        title: 'Configuration',
        loadComponent: () =>
          import('./subsystem-form/subsystem-form').then(
            (m) => m.SubsystemForm,
          ),
      },
    ],
  },
];

export default SETTINGS_ROUTES;
