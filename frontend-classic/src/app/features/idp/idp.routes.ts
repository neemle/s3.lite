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
 * Routes mounted under the shell menu leaf `identity/idp/openid/configurations`
 * (featureRoutes key 'identity/idp/openid/configurations'):
 *   identity/idp/openid/configurations              OpenID configuration list
 *   identity/idp/openid/configurations/add-idp      create a configuration
 *   identity/idp/openid/configurations/:idpName     view / edit / enable / delete (`_` = Default)
 *
 * The LDAP screen lives under the other menu leaf: see LDAP_ROUTES (ldap.routes.ts).
 */
export const IDP_ROUTES: Routes = [
  {
    path: '',
    pathMatch: 'full',
    title: 'OpenID configurations',
    loadComponent: () => import('./idp-list/idp-list').then((m) => m.IdpList),
  },
  {
    path: 'add-idp',
    title: 'Create OpenID configuration',
    loadComponent: () => import('./idp-add/idp-add').then((m) => m.IdpAdd),
  },
  {
    path: ':idpName',
    title: 'OpenID configuration',
    loadComponent: () =>
      import('./idp-details/idp-details').then((m) => m.IdpDetails),
  },
];

export { LDAP_ROUTES } from './ldap.routes';

export default IDP_ROUTES;
