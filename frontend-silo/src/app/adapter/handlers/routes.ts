// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { accountRoutes } from './account';
import { authRoutes } from './auth';
import { bucketRoutes } from './bucket';
import { configurationRoutes } from './configuration';
import { groupRoutes } from './group';
import { idpRoutes } from './idp';
import { inspectRoutes } from './inspect';
import { kmsRoutes } from './kms';
import { loggingRoutes } from './logging';
import { objectRoutes } from './object';
import { policyRoutes } from './policy';
import { publicRoutes } from './public';
import { releaseRoutes } from './release';
import { serviceRoutes } from './service';
import { serviceAccountRoutes } from './service-account';
import { systemRoutes } from './system';
import { userRoutes } from './user';

/** The route table of the console: every operation of the generated API client has an entry. */
export const CONSOLE_ROUTES: readonly Route[] = [
  ...accountRoutes,
  ...authRoutes,
  ...bucketRoutes,
  ...configurationRoutes,
  ...groupRoutes,
  ...idpRoutes,
  ...inspectRoutes,
  ...kmsRoutes,
  ...loggingRoutes,
  ...objectRoutes,
  ...policyRoutes,
  ...publicRoutes,
  ...releaseRoutes,
  ...serviceRoutes,
  ...serviceAccountRoutes,
  ...systemRoutes,
  ...userRoutes,
];
