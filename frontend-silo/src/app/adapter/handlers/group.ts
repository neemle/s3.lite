// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "group" tag of the console API. */
export const groupRoutes: readonly Route[] = [
  unsupported('RemoveGroup', 'DELETE', '/group/{name}'),
  unsupported('GroupInfo', 'GET', '/group/{name}'),
  unsupported('UpdateGroup', 'PUT', '/group/{name}'),
  unsupported('ListGroups', 'GET', '/groups'),
  unsupported('AddGroup', 'POST', '/groups'),
];
