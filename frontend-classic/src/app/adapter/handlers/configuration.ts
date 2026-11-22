// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { NotifEndpointResponse } from '../../api/models/notif-endpoint-response';
import { NotificationEndpoint } from '../../api/models/notification-endpoint';
import { SetConfigRequest } from '../../api/models/set-config-request';
import { SetConfigResponse } from '../../api/models/set-config-response';
import { ConfigText } from '../config/config-text';
import { Handler, Route } from '../console-call';
import { unsupported } from '../unsupported';

const notificationEndpointList: Handler = async (_call, client): Promise<NotifEndpointResponse> => ({ notification_endpoints: await client.notifications.endpoints() });

const addNotificationEndpoint: Handler = (call, client) => client.notifications.add(call.body as NotificationEndpoint);

/** Sets the keys of a subsystem or a target of it (`notify_webhook:1`); keys without a value are left as they are. */
const setConfig: Handler = async (call, client): Promise<SetConfigResponse> => {
  const pairs = (call.body as SetConfigRequest).key_values.map(({ key = '', value = '' }) => ({ key, value }));
  return client.config.set(ConfigText.line(call.params['name'], pairs));
};

/** Puts a subsystem or a target back to its defaults. */
const resetConfig: Handler = (call, client): Promise<SetConfigResponse> => client.config.reset(call.params['name']);

/** The operations of the "configuration" tag of the console API. */
export const configurationRoutes: readonly Route[] = [
  { operation: 'NotificationEndpointList', method: 'GET', pattern: '/admin/notification_endpoints', handler: notificationEndpointList },
  { operation: 'AddNotificationEndpoint', method: 'POST', pattern: '/admin/notification_endpoints', handler: addNotificationEndpoint },
  unsupported('ListConfig', 'GET', '/configs'),
  unsupported('ConfigInfo', 'GET', '/configs/{name}'),
  { operation: 'SetConfig', method: 'PUT', pattern: '/configs/{name}', handler: setConfig },
  { operation: 'ResetConfig', method: 'POST', pattern: '/configs/{name}/reset', handler: resetConfig },
  unsupported('ExportConfig', 'GET', '/configs/export'),
  unsupported('ConfigsImportPost', 'POST', '/configs/import'),
];
