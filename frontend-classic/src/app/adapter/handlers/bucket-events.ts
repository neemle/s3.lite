// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { BucketEventRequest } from '../../api/models/bucket-event-request';
import { ListBucketEventsResponse } from '../../api/models/list-bucket-events-response';
import { NotificationDeleteRequest } from '../../api/models/notification-delete-request';
import { Handler, Route } from '../console-call';

const listBucketEvents: Handler = async (call, client): Promise<ListBucketEventsResponse> => {
  const events = await client.subscriptions.list(call.params['bucket_name']);
  return { events, total: events.length };
};

const createBucketEvent: Handler = async (call, client) => {
  const { configuration, ignoreExisting } = call.body as BucketEventRequest;
  await client.subscriptions.add(call.params['bucket_name'], configuration, ignoreExisting ?? false);
  return undefined;
};

const deleteBucketEvent: Handler = async (call, client) => {
  await client.subscriptions.remove(call.params['bucket_name'], call.params['arn'], call.body as NotificationDeleteRequest);
  return undefined;
};

/** The event subscriptions of a bucket. */
export const bucketEventRoutes: readonly Route[] = [
  { operation: 'ListBucketEvents', method: 'GET', pattern: '/buckets/{bucket_name}/events', handler: listBucketEvents },
  { operation: 'CreateBucketEvent', method: 'POST', pattern: '/buckets/{bucket_name}/events', handler: createBucketEvent },
  { operation: 'DeleteBucketEvent', method: 'DELETE', pattern: '/buckets/{bucket_name}/events/{arn}', handler: deleteBucketEvent },
];
