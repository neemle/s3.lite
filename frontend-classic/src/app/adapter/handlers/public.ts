// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "public" tag of the console API. */
export const publicRoutes: readonly Route[] = [
  unsupported('DownloadSharedObject', 'GET', '/download-shared-object/{url}'),
];
