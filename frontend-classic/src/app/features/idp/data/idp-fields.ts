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
export type IdpFieldType = 'text' | 'password' | 'toggle';

/** Metadata of one key of an identity-provider configuration (drives forms and value lists). */
export interface IdpField {
  readonly key: string;
  readonly label: string;
  readonly tooltip: string;
  readonly placeholder: string;
  readonly type: IdpFieldType;
  readonly required: boolean;
  /** Write-only keys (secrets): entered in forms, never listed in the value view. */
  readonly editOnly: boolean;
}

export type IdpValues = Readonly<Record<string, string>>;

function field(
  key: string,
  label: string,
  more: Partial<IdpField> = {},
): IdpField {
  return {
    key,
    label,
    tooltip: '',
    placeholder: '',
    type: 'text',
    required: false,
    editOnly: false,
    ...more,
  };
}

export const OPENID_FIELDS: readonly IdpField[] = [
  field('config_url', 'Config URL', {
    required: true,
    tooltip: 'Config URL for identity provider configuration',
    placeholder:
      'https://identity-provider-url/.well-known/openid-configuration',
  }),
  field('client_id', 'Client ID', {
    required: true,
    tooltip: 'Identity provider Client ID',
    placeholder: 'Enter Client ID',
  }),
  field('client_secret', 'Client Secret', {
    required: true,
    tooltip: 'Identity provider Client Secret',
    placeholder: 'Enter Client Secret',
    type: 'password',
    editOnly: true,
  }),
  field('claim_name', 'Claim Name', {
    tooltip: 'Claim from which the server will read the policy or role to use',
    placeholder: 'Enter Claim Name',
  }),
  field('display_name', 'Display Name', { placeholder: 'Enter Display Name' }),
  field('claim_prefix', 'Claim Prefix', { placeholder: 'Enter Claim Prefix' }),
  field('scopes', 'Scopes', { placeholder: 'openid,profile,email' }),
  field('redirect_uri', 'Redirect URI', {
    placeholder: 'https://console-endpoint-url/oauth_callback',
  }),
  field('role_policy', 'Role Policy', { placeholder: 'readonly' }),
  field('claim_userinfo', 'Claim User Info', { type: 'toggle' }),
  field('redirect_uri_dynamic', 'Redirect URI Dynamic', { type: 'toggle' }),
];

export const LDAP_FIELDS: readonly IdpField[] = [
  field('server_insecure', 'Server Insecure', {
    type: 'toggle',
    tooltip: 'Disable SSL certificate verification',
  }),
  field('server_addr', 'Server Address', {
    required: true,
    tooltip: 'AD/LDAP server address e.g. "myldapserver.com:636"',
    placeholder: 'myldapserver.com:636',
  }),
  field('lookup_bind_dn', 'Lookup Bind DN', {
    required: true,
    tooltip:
      'DN (Distinguished Name) of the LDAP read-only service account used for DN and group lookups',
    placeholder: 'cn=admin,dc=min,dc=io',
  }),
  field('lookup_bind_password', 'Lookup Bind Password', {
    required: true,
    tooltip:
      'Password of the LDAP read-only service account used for DN and group lookups',
    placeholder: 'admin',
    type: 'password',
    editOnly: true,
  }),
  field('user_dn_search_base_dn', 'User DN Search Base', {
    required: true,
    placeholder: 'DC=example,DC=net',
  }),
  field('user_dn_search_filter', 'User DN Search Filter', {
    required: true,
    placeholder: '(sAMAccountName=%s)',
  }),
  field('group_search_base_dn', 'Group Search Base DN', {
    placeholder: 'ou=swengg,dc=min,dc=io',
  }),
  field('group_search_filter', 'Group Search Filter', {
    placeholder: '(&(objectclass=groupofnames)(member=%d))',
  }),
];

/** LDAP keys whose presence means "an LDAP server is configured". */
export const LDAP_CORE_KEYS: readonly string[] = [
  'server_addr',
  'lookup_bind_dn',
  'user_dn_search_base_dn',
  'user_dn_search_filter',
];
