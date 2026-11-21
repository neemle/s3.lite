// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "user" tag of the console API. */
export const userRoutes: readonly Route[] = [
  unsupported('RemoveUser', 'DELETE', '/user/{name}'),
  unsupported('GetUserInfo', 'GET', '/user/{name}'),
  unsupported('UpdateUserInfo', 'PUT', '/user/{name}'),
  unsupported('UpdateUserGroups', 'PUT', '/user/{name}/groups'),
  unsupported('CreateServiceAccountCredentials', 'POST', '/user/{name}/service-account-credentials'),
  unsupported('ListAUserServiceAccounts', 'GET', '/user/{name}/service-accounts'),
  unsupported('CreateAUserServiceAccount', 'POST', '/user/{name}/service-accounts'),
  unsupported('ListUsers', 'GET', '/users'),
  unsupported('AddUser', 'POST', '/users'),
  unsupported('BulkUpdateUsersGroups', 'PUT', '/users-groups-bulk'),
  unsupported('CheckUserServiceAccounts', 'POST', '/users/service-accounts'),
];
