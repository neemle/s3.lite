// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "configuration" tag of the console API. */
export const configurationRoutes: readonly Route[] = [
  unsupported('NotificationEndpointList', 'GET', '/admin/notification_endpoints'),
  unsupported('AddNotificationEndpoint', 'POST', '/admin/notification_endpoints'),
  unsupported('ListConfig', 'GET', '/configs'),
  unsupported('ConfigInfo', 'GET', '/configs/{name}'),
  unsupported('SetConfig', 'PUT', '/configs/{name}'),
  unsupported('ResetConfig', 'POST', '/configs/{name}/reset'),
  unsupported('ExportConfig', 'GET', '/configs/export'),
  unsupported('ConfigsImportPost', 'POST', '/configs/import'),
];
