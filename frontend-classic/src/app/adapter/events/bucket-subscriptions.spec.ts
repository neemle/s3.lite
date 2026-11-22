// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import one from '../fixtures/events/notification-one.json';
import two from '../fixtures/events/notification-two.json';
import { NotificationXml, Subscription } from '../s3-xml/notification-xml';
import { S3Api } from '../signing/s3-api';
import { BucketSubscriptions } from './bucket-subscriptions';

const ARN = 'arn:minio:sqs::1:webhook';
const stored = (events: string[], prefix = '', suffix = ''): Subscription => ({ kind: 'Queue', id: '', arn: ARN, events, prefix, suffix });

describe('BucketSubscriptions', () => {
  const subscriptions = vi.fn();
  const setSubscriptions = vi.fn();
  let service: BucketSubscriptions;

  beforeEach(() => {
    subscriptions.mockReset();
    setSubscriptions.mockReset().mockResolvedValue(undefined);
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({ providers: [{ provide: S3Api, useValue: { subscriptions, setSubscriptions } }] });
    service = TestBed.inject(BucketSubscriptions);
  });

  it('lists the subscriptions in the shape of the console (recorded documents)', async () => {
    subscriptions.mockResolvedValueOnce(NotificationXml.parse(one.body)).mockResolvedValueOnce(NotificationXml.parse(two.body));
    expect(await service.list('b')).toEqual([{ id: '', arn: ARN, events: ['put', 'delete'], prefix: 'img/', suffix: '.png' }]);
    const listed = await service.list('b');
    expect(listed[0]).toEqual({ id: 'plain', arn: ARN, events: ['get'], prefix: '', suffix: '' });
    expect(listed[1].events).toEqual(['replica', 'ilm', 'scanner']);
  });

  it('adds a subscription to the ones that exist and writes the whole list', async () => {
    const existing = stored(['s3:ObjectCreated:*']);
    subscriptions.mockResolvedValue([existing]);
    await service.add('b', { arn: ARN, events: ['delete', 'get'], prefix: 'img/', suffix: '' }, false);
    expect(setSubscriptions).toHaveBeenCalledWith('b', [existing, { kind: 'Queue', id: '', arn: ARN, events: ['s3:ObjectRemoved:*', 's3:ObjectAccessed:*'], prefix: 'img/', suffix: '' }]);
  });

  it('makes a topic or a function subscription when the ARN is one, and takes missing parts as empty', async () => {
    subscriptions.mockResolvedValue([]);
    await service.add('b', { arn: 'arn:aws:sns:us:1:t' }, false);
    await service.add('b', { arn: 'arn:aws:lambda:us:1:f' }, false);
    expect(setSubscriptions.mock.calls[0][1][0]).toMatchObject({ kind: 'Topic', events: [], prefix: '', suffix: '' });
    expect(setSubscriptions.mock.calls[1][1][0]).toMatchObject({ kind: 'CloudFunction' });
  });

  it('accepts the same subscription twice when told so, and refuses it otherwise', async () => {
    subscriptions.mockResolvedValue([stored(['s3:ObjectRemoved:*', 's3:ObjectCreated:*'], 'a/')]);
    const same = { arn: ARN, events: ['put', 'delete'] as const, prefix: 'a/', suffix: '' };
    await service.add('b', { ...same, events: [...same.events] }, true);
    expect(setSubscriptions).not.toHaveBeenCalled();
    await expect(service.add('b', { ...same, events: [...same.events] }, false)).rejects.toMatchObject({ status: 409 });
  });

  it('adds a subscription that differs in one of arn, events, prefix or suffix', async () => {
    subscriptions.mockResolvedValue([stored(['s3:ObjectCreated:*'], 'a/', '.txt')]);
    await service.add('b', { arn: 'arn:minio:sqs::2:webhook', events: ['put'], prefix: 'a/', suffix: '.txt' }, false);
    await service.add('b', { arn: ARN, events: ['get'], prefix: 'a/', suffix: '.txt' }, false);
    await service.add('b', { arn: ARN, events: ['put'], prefix: 'b/', suffix: '.txt' }, false);
    await service.add('b', { arn: ARN, events: ['put'], prefix: 'a/', suffix: '.gz' }, false);
    expect(setSubscriptions).toHaveBeenCalledTimes(4);
  });

  it('removes the subscription that has this target, events and filters, and keeps the others', async () => {
    const keep = stored(['s3:ObjectAccessed:*']);
    const drop = stored(['s3:ObjectRemoved:*', 's3:ObjectCreated:*'], 'img/', '.png');
    subscriptions.mockResolvedValue([keep, drop]);
    await service.remove('b', ARN, { events: ['delete', 'put'], prefix: 'img/', suffix: '.png' });
    expect(setSubscriptions).toHaveBeenCalledWith('b', [keep]);
  });

  it('says so when no subscription fits, whichever part differs', async () => {
    subscriptions.mockResolvedValue([stored(['s3:ObjectCreated:*'], 'img/', '.png')]);
    const miss = (arn: string, events: ('put' | 'get')[], prefix: string, suffix: string) => service.remove('b', arn, { events, prefix, suffix });
    await expect(miss('arn:minio:sqs::2:webhook', ['put'], 'img/', '.png')).rejects.toMatchObject({ status: 404 });
    await expect(miss(ARN, ['get'], 'img/', '.png')).rejects.toMatchObject({ status: 404 });
    await expect(miss(ARN, ['put'], '', '.png')).rejects.toMatchObject({ status: 404 });
    await expect(miss(ARN, ['put'], 'img/', '')).rejects.toMatchObject({ status: 404 });
    expect(setSubscriptions).not.toHaveBeenCalled();
  });
});
