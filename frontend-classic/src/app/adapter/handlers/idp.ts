// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "idp" tag of the console API. */
export const idpRoutes: readonly Route[] = [
  unsupported('ListConfigurations', 'GET', '/idp/{type}'),
  unsupported('CreateConfiguration', 'POST', '/idp/{type}'),
  unsupported('DeleteConfiguration', 'DELETE', '/idp/{type}/{name}'),
  unsupported('GetConfiguration', 'GET', '/idp/{type}/{name}'),
  unsupported('UpdateConfiguration', 'PUT', '/idp/{type}/{name}'),
  unsupported('GetLDAPEntities', 'POST', '/ldap-entities'),
];
