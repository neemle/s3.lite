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
export interface IdpHelp {
  readonly title: string;
  readonly paragraphs: readonly string[];
}

export const OPENID_HELP: IdpHelp = {
  title: 'Learn more about OpenID configurations',
  paragraphs: [
    'The server supports an OpenID Connect (OIDC) compatible identity ' +
      'provider such as Okta, KeyCloak, Dex, Google or Facebook for ' +
      'external management of user identities.',
    'Configuring an external identity provider enables single sign-on ' +
      'workflows, where applications authenticate against the provider ' +
      'before accessing the server.',
  ],
};

export const LDAP_HELP: IdpHelp = {
  title: 'Learn more about LDAP configurations',
  paragraphs: [
    'The server supports an Active Directory or LDAP (AD/LDAP) service ' +
      'for external management of user identities. An external identity ' +
      'provider enables single sign-on workflows.',
    'The server queries the configured AD/LDAP service to verify the ' +
      'credentials supplied by the application and optionally returns the ' +
      'groups the user belongs to. Two modes exist: Lookup-Bind and ' +
      'Username-Bind.',
    'Lookup-Bind is the preferred mode. Username-Bind is a legacy mode ' +
      'retained for backwards compatibility only.',
  ],
};
