// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "logging" tag of the console API. */
export const loggingRoutes: readonly Route[] = [
  unsupported('LogSearch', 'GET', '/logs/search', 'Audit log search is not available on this server'),
];
