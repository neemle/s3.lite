// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "kms" tag of the console API. */
export const kmsRoutes: readonly Route[] = [
  unsupported('KMSAPIs', 'GET', '/kms/apis'),
  unsupported('KMSListKeys', 'GET', '/kms/keys'),
  unsupported('KMSCreateKey', 'POST', '/kms/keys'),
  unsupported('KMSKeyStatus', 'GET', '/kms/keys/{name}'),
  unsupported('KMSMetrics', 'GET', '/kms/metrics'),
  unsupported('KMSStatus', 'GET', '/kms/status'),
  unsupported('KMSVersion', 'GET', '/kms/version'),
];
