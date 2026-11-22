// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { EventKinds } from './event-kinds';

describe('EventKinds', () => {
  it('names the S3 events of each kind, in the order of the kinds, each once', () => {
    expect(EventKinds.s3Events(['delete', 'put'])).toEqual(['s3:ObjectCreated:*', 's3:ObjectRemoved:*']);
    expect(EventKinds.s3Events(['get', 'replica', 'ilm'])).toEqual(['s3:ObjectAccessed:*', 's3:Replication:*', 's3:ObjectTransition:*']);
    expect(EventKinds.s3Events(['scanner'])).toEqual(['s3:Scanner:ManyVersions', 's3:Scanner:LargeVersions', 's3:Scanner:BigPrefix']);
    expect(EventKinds.s3Events([])).toEqual([]);
  });

  it('puts S3 events back into kinds, whatever the exact name, and leaves the bucket events out', () => {
    expect(EventKinds.typesOf(['s3:ObjectRemoved:Delete', 's3:ObjectCreated:Put', 's3:ObjectCreated:Copy'])).toEqual(['put', 'delete']);
    expect(EventKinds.typesOf(['s3:ObjectRestore:Post', 's3:Scanner:BigPrefix', 's3:Replication:OperationFailedReplication', 's3:ObjectAccessed:Get'])).toEqual(['get', 'replica', 'ilm', 'scanner']);
    expect(EventKinds.typesOf(['s3:BucketCreated:*'])).toEqual([]);
  });

  it('reads back what it wrote', () => {
    const all = ['put', 'delete', 'get', 'replica', 'ilm', 'scanner'] as const;
    expect(EventKinds.typesOf(EventKinds.s3Events(all))).toEqual([...all]);
  });
});
