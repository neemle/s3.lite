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
import { ConfigurationKv } from '../../../api/models/configuration-kv';
import { LDAP_CORE_KEYS, LDAP_FIELDS, IdpValues } from './idp-fields';

/** Config subsystem that holds the LDAP identity provider. */
export const LDAP_SUBSYSTEM = 'identity_ldap';

export interface LdapConfigState {
  readonly values: IdpValues;
  /** Key to the name of the environment variable that sets it. */
  readonly overrides: IdpValues;
  /** True when at least one core key has a value. */
  readonly configured: boolean;
  readonly enabled: boolean;
  /** True when a core key is set from the environment: the module cannot edit it. */
  readonly envOverride: boolean;
}

export const EMPTY_LDAP_CONFIG: LdapConfigState = {
  values: {},
  overrides: {},
  configured: false,
  enabled: false,
  envOverride: false,
};

function isSet(value: string | undefined): boolean {
  return !!value && value !== 'off';
}

function effectiveValue(item: ConfigurationKv): string {
  return item.env_override?.value ?? item.value ?? '';
}

/** Reduces the key/value list of `identity_ldap` to what the screen shows. */
export function parseLdapConfig(
  items: readonly ConfigurationKv[],
): LdapConfigState {
  const values: Record<string, string> = {};
  const overrides: Record<string, string> = {};
  for (const item of items) {
    if (!item.key) {
      continue;
    }
    values[item.key] = effectiveValue(item);
    if (item.env_override?.name) {
      overrides[item.key] = item.env_override.name;
    }
  }
  const configured = LDAP_CORE_KEYS.some((key) => isSet(values[key]));
  const flag = values['enable'];
  return {
    values,
    overrides,
    configured,
    enabled: configured && (flag === undefined || flag !== 'off'),
    envOverride: LDAP_CORE_KEYS.some((key) => key in overrides),
  };
}

/** Request body of "save": every known key, so cleared fields are cleared on the server. */
export function toKeyValues(values: IdpValues): ConfigurationKv[] {
  return LDAP_FIELDS.map((item) => ({
    key: item.key,
    value: values[item.key] ?? '',
  }));
}
