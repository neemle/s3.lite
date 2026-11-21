// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "object" tag of the console API. */
export const objectRoutes: readonly Route[] = [
  unsupported('DeleteMultipleObjects', 'POST', '/buckets/{bucket_name}/delete-objects'),
  unsupported('DeleteObject', 'DELETE', '/buckets/{bucket_name}/objects'),
  unsupported('ListObjects', 'GET', '/buckets/{bucket_name}/objects'),
  unsupported('Download Object', 'GET', '/buckets/{bucket_name}/objects/download'),
  unsupported('DownloadMultipleObjects', 'POST', '/buckets/{bucket_name}/objects/download-multiple'),
  unsupported('PutObjectLegalHold', 'PUT', '/buckets/{bucket_name}/objects/legalhold'),
  unsupported('GetObjectMetadata', 'GET', '/buckets/{bucket_name}/objects/metadata'),
  unsupported('PutObjectRestore', 'PUT', '/buckets/{bucket_name}/objects/restore'),
  unsupported('DeleteObjectRetention', 'DELETE', '/buckets/{bucket_name}/objects/retention'),
  unsupported('PutObjectRetention', 'PUT', '/buckets/{bucket_name}/objects/retention'),
  unsupported('ShareObject', 'GET', '/buckets/{bucket_name}/objects/share'),
  unsupported('PutObjectTags', 'PUT', '/buckets/{bucket_name}/objects/tags'),
  unsupported('BucketsBucketNameObjectsUploadPost', 'POST', '/buckets/{bucket_name}/objects/upload'),
];
