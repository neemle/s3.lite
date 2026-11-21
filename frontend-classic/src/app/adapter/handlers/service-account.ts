// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "service-account" tag of the console API. */
export const serviceAccountRoutes: readonly Route[] = [
  unsupported('CreateServiceAccountCreds', 'POST', '/service-account-credentials'),
  unsupported('ListUserServiceAccounts', 'GET', '/service-accounts'),
  unsupported('CreateServiceAccount', 'POST', '/service-accounts'),
  unsupported('DeleteServiceAccount', 'DELETE', '/service-accounts/{access_key}'),
  unsupported('GetServiceAccount', 'GET', '/service-accounts/{access_key}'),
  unsupported('UpdateServiceAccount', 'PUT', '/service-accounts/{access_key}'),
  unsupported('DeleteMultipleServiceAccounts', 'DELETE', '/service-accounts/delete-multi'),
];
