// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors. Taken from the signing code of the console in frontend/.
import { describe, expect, it } from 'vitest';
import { baseName, parentPrefix, parseBuckets, parseListing } from './s3-api';

describe('s3 answers', () => {
  it('reads the buckets of a list of buckets', () => {
    const buckets = parseBuckets(`<?xml version="1.0"?>
      <ListAllMyBucketsResult><Owner><ID>x</ID></Owner><Buckets>
        <Bucket><Name>photos</Name><CreationDate>2024-05-06T07:08:09.000Z</CreationDate></Bucket>
        <Bucket><Name>logs</Name><CreationDate>not a date</CreationDate></Bucket>
      </Buckets></ListAllMyBucketsResult>`);
    expect(buckets.map((bucket) => bucket.name)).toEqual(['photos', 'logs']);
    expect(buckets[0].created?.toISOString()).toBe('2024-05-06T07:08:09.000Z');
    expect(buckets[1].created).toBeNull();
  });

  it('reads the folders, the objects and the token of a listing', () => {
    const listing = parseListing(`<ListBucketResult>
      <IsTruncated>true</IsTruncated><NextContinuationToken>tok-2</NextContinuationToken>
      <Contents><Key>a/cat.png</Key><LastModified>2024-01-02T03:04:05.000Z</LastModified><ETag>"abc"</ETag><Size>1234</Size><StorageClass>STANDARD</StorageClass></Contents>
      <Contents><Key>a/empty</Key><Size>0</Size></Contents>
      <CommonPrefixes><Prefix>a/b/</Prefix></CommonPrefixes>
      <CommonPrefixes><Prefix>a/c/</Prefix></CommonPrefixes>
    </ListBucketResult>`);
    expect(listing.folders).toEqual(['a/b/', 'a/c/']);
    expect(listing.objects.map((object) => [object.key, object.size, object.etag, object.storageClass])).toEqual([
      ['a/cat.png', 1234, 'abc', 'STANDARD'],
      ['a/empty', 0, '', ''],
    ]);
    expect(listing.objects[1].modified).toBeNull();
    expect(listing.next).toBe('tok-2');
  });

  it('has no next page when the listing is not cut', () => {
    expect(parseListing('<ListBucketResult><IsTruncated>false</IsTruncated></ListBucketResult>')).toEqual({ folders: [], objects: [], next: undefined });
    // A token without the flag is not a next page.
    expect(parseListing('<ListBucketResult><NextContinuationToken>x</NextContinuationToken></ListBucketResult>').next).toBeUndefined();
  });

  it('names an object or a folder by its last part and goes one folder up', () => {
    expect(baseName('a/b/cat.png')).toBe('cat.png');
    expect(baseName('a/b/')).toBe('b');
    expect(baseName('top')).toBe('top');
    expect(parentPrefix('a/b/')).toBe('a/');
    expect(parentPrefix('a/')).toBe('');
    expect(parentPrefix('')).toBe('');
  });
});
