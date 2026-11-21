// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Bucket } from '../../api/models/bucket';
import { AccountBucket, BucketTagSet } from '../admin-api';
import { PolicyRules } from '../policy/policy-rules';
import { ServerClient } from '../server-client';
import { ApiError } from '../signing/signed-http';

/** The tags of a bucket as the console shows them (name to value); none when the bucket has no tags. */
export function tagsOf(tagSet: BucketTagSet | null | undefined): Record<string, string> | undefined {
  const tags = [tagSet?.TagSet?.Tag ?? []].flat();
  return tags.length > 0 ? Object.fromEntries(tags.map((tag) => [tag.Key, tag.Value])) : undefined;
}

/** One bucket of `/api/v1/account` in the shape the console shows. */
export function bucketOf(entry: AccountBucket): Bucket {
  const { details, access } = entry;
  return {
    name: entry.name,
    size: entry.size ?? 0,
    objects: entry.objects ?? 0,
    creation_date: entry.created,
    rw_access: { read: access?.read ?? false, write: access?.write ?? false },
    details: details && {
      versioning: details.versioning,
      versioningSuspended: details.versioningSuspended,
      locking: details.locking,
      replication: details.replication,
      tags: tagsOf(details.tags),
      quota: details.quota?.quota ? { quota: details.quota.quota, type: 'hard' } : undefined,
    },
  };
}

/** One bucket of the account with the access its policy gives to anonymous visitors (private, public or custom); the rules of a custom policy are read by the access screens. */
export async function readBucket(client: ServerClient, name: string): Promise<Bucket> {
  const entry = (await client.admin.account()).Buckets?.find((bucket) => bucket.name === name);
  if (!entry) {
    throw new ApiError(404, 'The specified bucket does not exist', 'NoSuchBucket');
  }
  const policy = await client.s3.bucketPolicy(name).catch((error: unknown) => {
    if (error instanceof ApiError && error.status === 403) {
      return null;
    }
    throw error;
  });
  return { ...bucketOf(entry), access: PolicyRules.parse(name, policy).kind(), definition: policy ?? undefined };
}
