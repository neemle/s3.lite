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
import { Route, Routes } from '@angular/router';

const metrics = () =>
  import('./metrics-page/metrics-page').then((m) => m.MetricsPage);
const logs = () => import('./logs-page/logs-page').then((m) => m.LogsPage);
const audit = () => import('./audit-page/audit-page').then((m) => m.AuditPage);

function page(
  path: string,
  title: string,
  load: Route['loadComponent'],
): Route {
  return { path, pathMatch: 'full', title, loadComponent: load };
}

/**
 * Per-menu-leaf routes: the shell mounts one of these under the menu path itself
 * (`featureRoutes['tools/metrics']`, `['tools/logs']`, `['tools/audit-logs']`), so each is a
 * single page at the empty child path.
 */
export const METRICS_ROUTES: Routes = [page('', 'Metrics', metrics)];
export const LOGS_ROUTES: Routes = [page('', 'Logs', logs)];
export const AUDIT_LOGS_ROUTES: Routes = [page('', 'Audit Logs', audit)];

/**
 * The whole feature, to be mounted once under `tools`:
 *   tools                -> redirects to tools/metrics
 *   tools/metrics        Metrics dashboard (Info, Usage, Traffic, Resources tabs)
 *   tools/logs           Live console log stream
 *   tools/audit-logs     Audit (request info) log search
 */
export const MONITORING_ROUTES: Routes = [
  { path: '', pathMatch: 'full', redirectTo: 'metrics' },
  page('metrics', 'Metrics', metrics),
  page('logs', 'Logs', logs),
  page('audit-logs', 'Audit Logs', audit),
];

export default MONITORING_ROUTES;
