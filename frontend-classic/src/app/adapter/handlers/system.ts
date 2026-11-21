// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "system" tag of the console API. */
export const systemRoutes: readonly Route[] = [
  unsupported('ArnList', 'GET', '/admin/arns'),
  unsupported('AdminInfo', 'GET', '/admin/info'),
  unsupported('DashboardWidgetDetails', 'GET', '/admin/info/widgets/{widgetId}', 'The dashboard widgets need Prometheus, which is not configured on this server'),
  unsupported('ListNodes', 'GET', '/nodes'),
];
