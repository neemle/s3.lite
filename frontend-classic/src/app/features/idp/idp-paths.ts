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
/** Identity-provider type segment used by the `/idp/{type}` API. */
export const OPENID_TYPE = 'openid';

/** Name the server gives the unnamed (default) configuration. */
export const DEFAULT_IDP_ID = '_';

/** Absolute URL of the OpenID configuration list (the menu leaf mounting IDP_ROUTES). */
export const OPENID_BASE = '/identity/idp/openid/configurations';

/** Segment of the "create configuration" screen below the list. */
export const ADD_SEGMENT = 'add-idp';

export function isDefaultIdp(name: string): boolean {
  return name === DEFAULT_IDP_ID;
}

export function idpDisplayName(name: string | undefined): string {
  const value = name ?? '';
  return isDefaultIdp(value) ? 'Default' : value;
}

export function idpDetailsUrl(name: string): string[] {
  return [OPENID_BASE, name];
}
