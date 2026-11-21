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
import { FeatureFlags } from '../../../core/auth/session-store';
import { MenuGroup, MenuItem } from './menu.config';

export type ScopeCheck = (scopes: readonly string[]) => boolean;

function featureAllows(item: MenuItem, features: FeatureFlags): boolean {
  return (
    (!item.requiresFeature || features[item.requiresFeature]) &&
    (!item.hiddenByFeature || !features[item.hiddenByFeature])
  );
}

function visibleItem(
  item: MenuItem,
  features: FeatureFlags,
  allowed: ScopeCheck,
): MenuItem | null {
  if (!featureAllows(item, features)) {
    return null;
  }
  if (item.children) {
    const children = item.children
      .map((child) => visibleItem(child, features, allowed))
      .filter((child): child is MenuItem => child !== null);
    return children.length > 0 ? { ...item, children } : null;
  }
  return !item.scopes || allowed(item.scopes) ? item : null;
}

/** Menu pruned by feature flags and the user's UI permissions; empty groups are dropped. */
export function visibleMenu(
  groups: readonly MenuGroup[],
  features: FeatureFlags,
  allowed: ScopeCheck,
): MenuGroup[] {
  return groups
    .map((group) => ({
      ...group,
      items: group.items
        .map((item) => visibleItem(item, features, allowed))
        .filter((item): item is MenuItem => item !== null),
    }))
    .filter((group) => group.items.length > 0);
}
