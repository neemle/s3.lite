// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import empty from '../fixtures/events/notification-empty.json';
import one from '../fixtures/events/notification-one.json';
import two from '../fixtures/events/notification-two.json';
import { NotificationXml, Subscription } from './notification-xml';

const ARN = 'arn:minio:sqs::1:webhook';

describe('NotificationXml', () => {
  it('reads a recorded empty document as no subscriptions', () => {
    expect(NotificationXml.parse(empty.body)).toEqual([]);
  });

  it('reads a recorded subscription with a prefix and a suffix', () => {
    expect(NotificationXml.parse(one.body)).toEqual([
      { kind: 'Queue', id: '', arn: ARN, events: ['s3:ObjectCreated:*', 's3:ObjectRemoved:*'], prefix: 'img/', suffix: '.png' },
    ]);
  });

  it('reads several recorded subscriptions, with an id and without a filter', () => {
    const [plain, many] = NotificationXml.parse(two.body);
    expect(plain).toEqual({ kind: 'Queue', id: 'plain', arn: ARN, events: ['s3:ObjectAccessed:*'], prefix: '', suffix: '' });
    expect(many.events).toHaveLength(6);
    expect(many.events[0]).toBe('s3:Scanner:ManyVersions');
  });

  it('reads topics and functions as well, and filter rules in any case', () => {
    const text =
      '<NotificationConfiguration>' +
      '<TopicConfiguration><Topic>arn:aws:sns:::t</Topic><Event>s3:ObjectCreated:*</Event></TopicConfiguration>' +
      '<CloudFunctionConfiguration><Id>f</Id><CloudFunction>arn:aws:lambda:::f</CloudFunction><Event>s3:ObjectRemoved:*</Event>' +
      '<Filter><S3Key><FilterRule><Name>Prefix</Name><Value>a/</Value></FilterRule></S3Key></Filter></CloudFunctionConfiguration>' +
      '</NotificationConfiguration>';
    expect(NotificationXml.parse(text)).toEqual([
      { kind: 'Topic', id: '', arn: 'arn:aws:sns:::t', events: ['s3:ObjectCreated:*'], prefix: '', suffix: '' },
      { kind: 'CloudFunction', id: 'f', arn: 'arn:aws:lambda:::f', events: ['s3:ObjectRemoved:*'], prefix: 'a/', suffix: '' },
    ]);
  });

  it('builds an empty document, which clears the notifications', () => {
    expect(NotificationXml.build([])).toBe('<NotificationConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"></NotificationConfiguration>');
  });

  it('builds subscriptions with and without id and filters, in their own element', () => {
    const subscriptions: Subscription[] = [
      { kind: 'Queue', id: '', arn: ARN, events: ['s3:ObjectCreated:*'], prefix: '', suffix: '' },
      { kind: 'Queue', id: 'x', arn: ARN, events: ['s3:ObjectRemoved:*'], prefix: 'a&b/', suffix: '.txt' },
      { kind: 'Topic', id: '', arn: 'arn:aws:sns:::t', events: [], prefix: '', suffix: '.gz' },
    ];
    const text = NotificationXml.build(subscriptions);
    expect(text).toContain(`<QueueConfiguration><Queue>${ARN}</Queue><Event>s3:ObjectCreated:*</Event></QueueConfiguration>`);
    expect(text).toContain(
      `<QueueConfiguration><Id>x</Id><Queue>${ARN}</Queue><Event>s3:ObjectRemoved:*</Event><Filter><S3Key><FilterRule><Name>prefix</Name><Value>a&amp;b/</Value></FilterRule><FilterRule><Name>suffix</Name><Value>.txt</Value></FilterRule></S3Key></Filter></QueueConfiguration>`,
    );
    expect(text).toContain('<TopicConfiguration><Topic>arn:aws:sns:::t</Topic><Filter><S3Key><FilterRule><Name>suffix</Name><Value>.gz</Value></FilterRule></S3Key></Filter></TopicConfiguration>');
  });

  it('writes what it reads', () => {
    const subscriptions = NotificationXml.parse(two.body);
    expect(NotificationXml.parse(NotificationXml.build(subscriptions))).toEqual(subscriptions);
  });
});
