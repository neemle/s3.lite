// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Handler, Route } from '../console-call';

const restartService: Handler = async (_call, client) => {
  await client.admin.restart();
  return undefined;
};

/** The operations of the "service" tag of the console API. */
export const serviceRoutes: readonly Route[] = [
  { operation: 'RestartService', method: 'POST', pattern: '/service/restart', handler: restartService },
];
