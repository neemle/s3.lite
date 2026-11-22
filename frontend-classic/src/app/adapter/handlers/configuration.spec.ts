// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it, vi } from 'vitest';
import { AdminApi } from '../admin-api';
import { ConfigApi } from '../config/config-api';
import { Handler, Route } from '../console-call';
import { NotificationTargets } from '../events/notification-targets';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { configurationRoutes } from './configuration';
import { serviceRoutes } from './service';
import { systemRoutes } from './system';

function handler(routes: readonly Route[], operation: string): Handler {
  return routes.find((route) => route.operation === operation)!.handler;
}

describe('the notification targets', () => {
  it('lists the ARNs and the targets', async () => {
    const notifications = { arns: vi.fn().mockResolvedValue(['arn:a']), endpoints: vi.fn().mockResolvedValue([{ service: 'webhook', account_id: '1', status: 'online' }]), add: vi.fn() };
    const { client } = fakeServerClient({}, [{ provide: NotificationTargets, useValue: notifications }]);
    expect(await handler(systemRoutes, 'ArnList')(callOf(), client)).toEqual({ arns: ['arn:a'] });
    expect(await handler(configurationRoutes, 'NotificationEndpointList')(callOf(), client)).toEqual({ notification_endpoints: [{ service: 'webhook', account_id: '1', status: 'online' }] });
  });

  it('adds a target', async () => {
    const endpoint = { service: 'webhook', account_id: '2', properties: { endpoint: 'http://h/' } };
    const notifications = { add: vi.fn().mockResolvedValue({ ...endpoint, restart: true }) };
    const { client } = fakeServerClient({}, [{ provide: NotificationTargets, useValue: notifications }]);
    expect(await handler(configurationRoutes, 'AddNotificationEndpoint')(callOf({ body: endpoint }), client)).toEqual({ ...endpoint, restart: true });
    expect(notifications.add).toHaveBeenCalledWith(endpoint);
  });
});

describe('SetConfig and ResetConfig', () => {
  it('sets the keys of a target as one line of the config', async () => {
    const config = { set: vi.fn().mockResolvedValue({ restart: true }), reset: vi.fn().mockResolvedValue({ restart: false }) };
    const { client } = fakeServerClient({}, [{ provide: ConfigApi, useValue: config }]);
    const body = { key_values: [{ key: 'endpoint', value: 'http://h/' }, { key: 'comment' }, { value: 'orphan' }] };
    expect(await handler(configurationRoutes, 'SetConfig')(callOf({ params: { name: 'notify_webhook:1' }, body }), client)).toEqual({ restart: true });
    expect(config.set).toHaveBeenCalledWith('notify_webhook:1 endpoint=http://h/ comment= =orphan');
    expect(await handler(configurationRoutes, 'ResetConfig')(callOf({ params: { name: 'notify_webhook:1' } }), client)).toEqual({ restart: false });
    expect(config.reset).toHaveBeenCalledWith('notify_webhook:1');
  });
});

describe('RestartService', () => {
  it('asks the server to restart', async () => {
    const admin = { restart: vi.fn().mockResolvedValue(undefined) };
    const { client } = fakeServerClient({}, [{ provide: AdminApi, useValue: admin }]);
    expect(await handler(serviceRoutes, 'RestartService')(callOf(), client)).toBeUndefined();
    expect(admin.restart).toHaveBeenCalled();
  });
});
