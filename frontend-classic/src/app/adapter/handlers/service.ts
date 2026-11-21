// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "service" tag of the console API. */
export const serviceRoutes: readonly Route[] = [
  unsupported('RestartService', 'POST', '/service/restart'),
];
