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
import { permissionMatch } from '../../core/permissions/permission-match';
import { ADMIN_SCOPES, kmsScopes } from './common/admin-scopes';
import { StubRouteData } from './common/stub-page/stub-page';

const stubPage = () =>
  import('./common/stub-page/stub-page').then((m) => m.AdminStubPage);

/** A route that is only reachable with at least one of the UI scopes. */
function gated(route: Route, scopes: readonly string[]): Route {
  return {
    ...route,
    canMatch: [permissionMatch],
    data: { ...route.data, scopes },
  };
}

function stub(
  path: string,
  scopes: readonly string[],
  data: StubRouteData,
): Route {
  return gated(
    { path, title: data.title, data, loadComponent: stubPage },
    scopes,
  );
}

const EVENT_SCOPES = [ADMIN_SCOPES.serverInfo, ADMIN_SCOPES.configUpdate];

const EVENT_DESTINATION_ROUTES: Routes = [
  gated(
    {
      path: 'settings/event-destinations',
      title: 'Event Destinations',
      loadComponent: () =>
        import('./event-destinations/destination-list/destination-list').then(
          (m) => m.DestinationList,
        ),
    },
    EVENT_SCOPES,
  ),
  gated(
    {
      path: 'settings/event-destinations/add',
      title: 'Add Event Destination',
      loadComponent: () =>
        import('./event-destinations/target-type-selector/target-type-selector').then(
          (m) => m.TargetTypeSelector,
        ),
    },
    [ADMIN_SCOPES.configUpdate],
  ),
  gated(
    {
      path: 'settings/event-destinations/add/:service',
      title: 'Add Event Destination',
      loadComponent: () =>
        import('./event-destinations/add-destination/add-destination').then(
          (m) => m.AddDestination,
        ),
    },
    [ADMIN_SCOPES.configUpdate],
  ),
];

const KMS_ROUTES: Routes = [
  gated(
    {
      path: 'kms/status',
      title: 'Encryption Status',
      loadComponent: () =>
        import('./kms/kms-status-page/kms-status-page').then(
          (m) => m.KmsStatusPage,
        ),
    },
    kmsScopes(ADMIN_SCOPES.kmsStatus),
  ),
  gated(
    {
      path: 'kms/keys',
      title: 'Encryption Keys',
      loadComponent: () =>
        import('./kms/kms-keys-page/kms-keys-page').then((m) => m.KmsKeysPage),
    },
    kmsScopes(ADMIN_SCOPES.kmsListKeys, ADMIN_SCOPES.kmsCreateKey),
  ),
  gated(
    {
      path: 'kms/add-key',
      title: 'Create Key',
      loadComponent: () =>
        import('./kms/kms-add-key-page/kms-add-key-page').then(
          (m) => m.KmsAddKeyPage,
        ),
    },
    kmsScopes(ADMIN_SCOPES.kmsCreateKey),
  ),
  stub('kms/import-key', kmsScopes(ADMIN_SCOPES.kmsImportKey), {
    title: 'Import Key',
    icon: 'upload_file',
    message:
      'Importing keys is not available: swagger.yml has no KMS import operation.',
  }),
];

const STUB_ROUTES: Routes = [
  stub('settings/tiers', [ADMIN_SCOPES.configUpdate], {
    title: 'Tiers',
    icon: 'layers',
    message:
      'Remote tiers are not available: swagger.yml has no tier operations.',
  }),
  stub('settings/site-replication', [ADMIN_SCOPES.configUpdate], {
    title: 'Site Replication',
    icon: 'sync_alt',
    message:
      'Site replication is not available: swagger.yml has no site replication operations.',
  }),
  stub('support/diagnostics', [ADMIN_SCOPES.serverInfo], {
    title: 'Diagnostics',
    icon: 'support_agent',
    message:
      'Support diagnostics are not available: swagger.yml has no call-home or health bundle.',
  }),
];

/**
 * Admin screens. Every path is absolute below the shell (no menu-leaf nesting) and carries its own
 * permission gate, so mount the whole array once at the shell root:
 *   settings/event-destinations, settings/event-destinations/add, .../add/:service,
 *   kms/status, kms/keys, kms/add-key, kms/import-key (stub),
 *   settings/tiers, settings/site-replication, support/diagnostics (stubs).
 */
export const ADMIN_ROUTES: Routes = [
  ...EVENT_DESTINATION_ROUTES,
  ...KMS_ROUTES,
  ...STUB_ROUTES,
];

export default ADMIN_ROUTES;
