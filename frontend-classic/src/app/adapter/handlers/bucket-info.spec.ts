// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { AccountBucket } from '../admin-api';
import accountOneTag from '../fixtures/bucket/account-bucket-one-tag.json';
import accountTwoTags from '../fixtures/bucket/account-bucket-two-tags.json';
import { bucketOf, tagsOf } from './bucket-info';

const entryOf = (fixture: { body: string }): AccountBucket => JSON.parse(fixture.body) as AccountBucket;

describe('tagsOf', () => {
  it('reads the tag set of S3 the way the account lists it: one tag is an object, several are a list (recorded)', () => {
    expect(tagsOf(entryOf(accountOneTag).details?.tags)).toEqual({ env: 'prod' });
    expect(tagsOf(entryOf(accountTwoTags).details?.tags)).toEqual({ env: 'prod', 'a key': 'a value' });
  });

  it('has no tags for a bucket without any', () => {
    expect(tagsOf(null)).toBeUndefined();
    expect(tagsOf(undefined)).toBeUndefined();
    expect(tagsOf({})).toBeUndefined();
    expect(tagsOf({ TagSet: null })).toBeUndefined();
    expect(tagsOf({ TagSet: { Tag: [] } })).toBeUndefined();
  });

  it('shows the tags in the bucket of the console', () => {
    expect(bucketOf(entryOf(accountTwoTags)).details?.tags).toEqual({ env: 'prod', 'a key': 'a value' });
  });
});
