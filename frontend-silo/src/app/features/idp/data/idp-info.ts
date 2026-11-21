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
import { IdpServerConfigurationInfo } from '../../../api/models/idp-server-configuration-info';
import { isDefaultIdp } from '../idp-paths';
import { IdpValues } from './idp-fields';

export interface ParsedIdp {
  readonly values: IdpValues;
  /** Key to the environment variable that sets it. */
  readonly overrides: IdpValues;
  readonly enabled: boolean;
}

/** Environment variable that would set an OpenID key of the named configuration. */
export function openIdEnvName(key: string, name: string): string {
  const suffix = isDefaultIdp(name) ? '' : `_${name}`;
  return `S3LITE_IDENTITY_OPENID_${key.toUpperCase()}${suffix}`;
}

export function parseIdpInfo(
  info: readonly IdpServerConfigurationInfo[],
  name: string,
): ParsedIdp {
  const values: Record<string, string> = {};
  const overrides: Record<string, string> = {};
  let enabled = false;
  for (const item of info) {
    if (!item.key) {
      continue;
    }
    values[item.key] = item.value ?? '';
    if (item.key === 'enable') {
      enabled = item.value === 'on';
    }
    if (item.isEnv) {
      overrides[item.key] = openIdEnvName(item.key, name);
    }
  }
  return { values, overrides, enabled };
}
