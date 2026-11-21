// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "account" tag of the console API. */
export const accountRoutes: readonly Route[] = [
  unsupported('AccountChangePassword', 'POST', '/account/change-password'),
  unsupported('ChangeUserPassword', 'POST', '/account/change-user-password'),
];
