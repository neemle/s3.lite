// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { ArnsResponse } from '../../api/models/arns-response';
import { Handler, Route } from '../console-call';
import { unsupported } from '../unsupported';

const arnList: Handler = async (_call, client): Promise<ArnsResponse> => ({ arns: await client.notifications.arns() });

/** The operations of the "system" tag of the console API. */
export const systemRoutes: readonly Route[] = [
  { operation: 'ArnList', method: 'GET', pattern: '/admin/arns', handler: arnList },
  unsupported('AdminInfo', 'GET', '/admin/info'),
  unsupported('DashboardWidgetDetails', 'GET', '/admin/info/widgets/{widgetId}', 'The dashboard widgets need Prometheus, which is not configured on this server'),
  unsupported('ListNodes', 'GET', '/nodes'),
];
