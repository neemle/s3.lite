// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "inspect" tag of the console API. */
export const inspectRoutes: readonly Route[] = [
  unsupported('Inspect', 'GET', '/admin/inspect'),
];
