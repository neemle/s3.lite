// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { NotificationConfig } from '../../api/models/notification-config';
import { NotificationDeleteRequest } from '../../api/models/notification-delete-request';
import { S3Api } from '../signing/s3-api';
import { ApiError } from '../signing/signed-http';
import { Subscription, SubscriptionKind } from '../s3-xml/notification-xml';
import { EventKinds } from './event-kinds';

/** The kind of target an ARN names: the service is the third part (`sqs`, `sns`, `lambda`). */
function kindOf(arn: string): SubscriptionKind {
  const service = arn.split(':')[2];
  return service === 'sns' ? 'Topic' : service === 'lambda' ? 'CloudFunction' : 'Queue';
}

/** The same events, whatever the order. */
function sameEvents(left: readonly string[], right: readonly string[]): boolean {
  return [...left].sort().join(',') === [...right].sort().join(',');
}

/** The event subscriptions of a bucket: what the console lists, adds and removes, written back as the whole S3 document. */
@Injectable({ providedIn: 'root' })
export class BucketSubscriptions {
  private readonly s3 = inject(S3Api);

  /** The subscriptions of the bucket in the shape of the console; events of no kind of the console are not shown. */
  async list(bucket: string): Promise<NotificationConfig[]> {
    const subscriptions = await this.s3.subscriptions(bucket);
    return subscriptions.map((subscription) => ({
      id: subscription.id,
      arn: subscription.arn,
      events: EventKinds.typesOf(subscription.events),
      prefix: subscription.prefix,
      suffix: subscription.suffix,
    }));
  }

  /** Adds a subscription; the same one twice is accepted (and not repeated) when `ignoreExisting` says so. */
  async add(bucket: string, config: NotificationConfig, ignoreExisting: boolean): Promise<void> {
    const subscriptions = await this.s3.subscriptions(bucket);
    const added: Subscription = {
      kind: kindOf(config.arn),
      id: '',
      arn: config.arn,
      events: EventKinds.s3Events(config.events ?? []),
      prefix: config.prefix ?? '',
      suffix: config.suffix ?? '',
    };
    if (subscriptions.some((subscription) => this.isSame(subscription, added))) {
      if (ignoreExisting) {
        return;
      }
      throw new ApiError(409, 'The bucket has this subscription already');
    }
    await this.s3.setSubscriptions(bucket, [...subscriptions, added]);
  }

  /** Removes the subscription of this target with these events and filters. */
  async remove(bucket: string, arn: string, request: NotificationDeleteRequest): Promise<void> {
    const subscriptions = await this.s3.subscriptions(bucket);
    const wanted = EventKinds.s3Events(request.events);
    const index = subscriptions.findIndex((subscription) => subscription.arn === arn && subscription.prefix === request.prefix && subscription.suffix === request.suffix && sameEvents(EventKinds.s3Events(EventKinds.typesOf(subscription.events)), wanted));
    if (index < 0) {
      throw new ApiError(404, 'The bucket has no such subscription');
    }
    await this.s3.setSubscriptions(bucket, subscriptions.filter((_, position) => position !== index));
  }

  private isSame(existing: Subscription, added: Subscription): boolean {
    return existing.arn === added.arn && existing.prefix === added.prefix && existing.suffix === added.suffix && sameEvents(EventKinds.s3Events(EventKinds.typesOf(existing.events)), added.events);
  }
}
