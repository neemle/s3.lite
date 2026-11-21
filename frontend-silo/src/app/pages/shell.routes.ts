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
import { DEFAULT_LANDING } from '../core/auth/redirect-path';
import { permissionMatch } from '../core/permissions/permission-match';
import { MenuItem, menuLeaves } from '../features/shell/nav-menu/menu.config';

type RouteLoader = () => Promise<Routes>;

const placeholder = () =>
  import('./placeholder-page/placeholder-page').then((m) => m.PlaceholderPage);

/** Permission gate shared by a menu leaf and every route that replaces its placeholder. */
function leafGate(item: MenuItem): Pick<Route, 'canMatch' | 'data'> {
  return {
    canMatch: [permissionMatch],
    data: { scopes: item.scopes, title: item.label },
  };
}

/**
 * Feature routes mounted under the menu leaf of the same path (the feature declares them relative to
 * it). The leaf keeps its permission gate and title.
 */
const leafFeatures: Record<string, RouteLoader> = {
  browser: () =>
    import('../features/browser/browser.routes').then((m) => m.BROWSER_ROUTES),
  buckets: () =>
    import('../features/buckets/buckets.routes').then((m) => m.BUCKETS_ROUTES),
  'identity/idp/openid/configurations': () =>
    import('../features/idp/idp.routes').then((m) => m.IDP_ROUTES),
  'identity/ldap/configuration': () =>
    import('../features/idp/ldap.routes').then((m) => m.LDAP_ROUTES),
  'settings/configurations': () =>
    import('../features/settings/settings.routes').then(
      (m) => m.SETTINGS_ROUTES,
    ),
};

/**
 * Feature route sets that span several menu leaves. The feature declares the paths below `base`;
 * every route inherits the gate of the menu leaf whose path is a prefix of its full path. Routes
 * that already carry their own `canMatch` (admin) are left alone.
 */
interface FeatureMount {
  /** Shell path the set hangs under ('' for sets declared with full paths). */
  readonly base: string;
  readonly load: RouteLoader;
}

const featureMounts: readonly FeatureMount[] = [
  {
    base: 'identity',
    load: () =>
      import('../features/identity/identity.routes').then(
        (m) => m.IDENTITY_ROUTES,
      ),
  },
  {
    base: '',
    load: () =>
      import('../features/access/access.routes').then((m) => m.ACCESS_ROUTES),
  },
  {
    base: '',
    load: () =>
      import('../features/admin/admin.routes').then((m) => m.ADMIN_ROUTES),
  },
  {
    base: 'tools',
    load: () =>
      import('../features/monitoring/monitoring.routes').then(
        (m) => m.MONITORING_ROUTES,
      ),
  },
];

const leaves = menuLeaves().filter((item) => item.path);

/** The menu leaf a full shell path belongs to (the leaf path or any path below it). */
function leafOf(fullPath: string): MenuItem | undefined {
  return leaves
    .filter(
      (item) => fullPath === item.path || fullPath.startsWith(`${item.path}/`),
    )
    .sort((a, b) => b.path!.length - a.path!.length)[0];
}

function withLeafGates(base: string, routes: Routes): Routes {
  return routes.map((route) => {
    if (route.canMatch || route.redirectTo !== undefined) {
      return route;
    }
    const full = [base, route.path].filter(Boolean).join('/');
    const leaf = leafOf(full);
    if (!leaf) {
      return route;
    }
    const gate = leafGate(leaf);
    return { ...route, ...gate, data: { ...route.data, ...gate.data } };
  });
}

function mountRoute({ base, load }: FeatureMount): Route {
  return {
    path: base,
    loadChildren: () => load().then((routes) => withLeafGates(base, routes)),
  };
}

/** One permission-gated route per menu leaf; feature pages replace the placeholder. */
function menuRoute(item: MenuItem): Route {
  const children = item.path ? leafFeatures[item.path] : undefined;
  if (children) {
    return { path: item.path, ...leafGate(item), loadChildren: children };
  }
  return {
    path: item.path,
    title: item.label,
    ...leafGate(item),
    loadComponent: placeholder,
  };
}

/**
 * Children of the authenticated shell, in matching order: leaves owned by one feature, the
 * multi-leaf feature mounts (a mount that matches none of its children falls through, e.g.
 * `identity/ldap/configuration` against the identity set), then the placeholders of the leaves no
 * feature serves yet, then the 404.
 */
export const shellRoutes: Routes = [
  { path: '', pathMatch: 'full', redirectTo: DEFAULT_LANDING.slice(1) },
  ...leaves.filter((item) => leafFeatures[item.path!]).map(menuRoute),
  ...featureMounts.map(mountRoute),
  ...leaves.filter((item) => !leafFeatures[item.path!]).map(menuRoute),
  {
    path: '**',
    title: 'Not found',
    loadComponent: () =>
      import('./not-found-page/not-found-page').then((m) => m.NotFoundPage),
  },
];
