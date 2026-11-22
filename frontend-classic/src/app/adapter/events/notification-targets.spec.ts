// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AdminApi } from '../admin-api';
import { ConfigApi } from '../config/config-api';
import info from '../fixtures/events/info-with-webhook.json';
import { NotificationTargets } from './notification-targets';

describe('NotificationTargets', () => {
  const infoCall = vi.fn();
  const set = vi.fn();
  let targets: NotificationTargets;

  beforeEach(() => {
    infoCall.mockReset();
    set.mockReset();
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({
      providers: [
        { provide: AdminApi, useValue: { info: infoCall } },
        { provide: ConfigApi, useValue: { set } },
      ],
    });
    targets = TestBed.inject(NotificationTargets);
  });

  it('lists the ARNs of a recorded info answer, none for a server without targets', async () => {
    infoCall.mockResolvedValueOnce(JSON.parse(info.body)).mockResolvedValueOnce({ services: {} });
    expect(await targets.arns()).toEqual(['arn:minio:sqs::1:webhook']);
    expect(await targets.arns()).toEqual([]);
  });

  it('lists the targets of a recorded info answer by service and name with their state', async () => {
    infoCall.mockResolvedValueOnce(JSON.parse(info.body));
    expect(await targets.endpoints()).toEqual([{ service: 'webhook', account_id: '1', status: 'online' }]);
  });

  it('lists several services and targets, and none for a server that has no services section', async () => {
    infoCall
      .mockResolvedValueOnce({ services: { notifications: [{ webhook: [{ a: { status: 'online' } }, { b: { status: 'offline' } }] }, { kafka: [{ k: {} }] }] } })
      .mockResolvedValueOnce({});
    expect(await targets.endpoints()).toEqual([
      { service: 'webhook', account_id: 'a', status: 'online' },
      { service: 'webhook', account_id: 'b', status: 'offline' },
      { service: 'kafka', account_id: 'k', status: undefined },
    ]);
    expect(await targets.endpoints()).toEqual([]);
  });

  it('saves a target as a line of the config and says whether the server has to restart', async () => {
    set.mockResolvedValue({ restart: true });
    const reply = await targets.add({ service: 'webhook', account_id: 'two', properties: { endpoint: 'http://h/x', comment: 'a b' } });
    expect(set).toHaveBeenCalledWith('notify_webhook:two endpoint=http://h/x comment="a b"');
    expect(reply).toEqual({ service: 'webhook', account_id: 'two', properties: { endpoint: 'http://h/x', comment: 'a b' }, restart: true });
  });
});
