// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { BucketObject } from '../../api/models/bucket-object';
import { DeleteFile } from '../../api/models/delete-file';
import { ListObjectsResponse } from '../../api/models/list-objects-response';
import { Metadata } from '../../api/models/metadata';
import { PutObjectLegalHoldRequest } from '../../api/models/put-object-legal-hold-request';
import { PutObjectRetentionRequest } from '../../api/models/put-object-retention-request';
import { PutObjectTagsRequest } from '../../api/models/put-object-tags-request';
import { ConsoleCall, Handler, QueryParams, Route } from '../console-call';
import { ObjectDetails } from '../objects/object-details-reader';
import { ShareExpiry } from '../objects/share-expiry';
import { ListedObject } from '../s3-xml/listing-xml';
import { ApiError } from '../signing/signed-http';
import { unsupported } from '../unsupported';

/** The bucket, the key and the version an object call is about. */
interface ObjectTarget {
  bucket: string;
  key: string;
  versionId?: string;
}

function targetOf(call: ConsoleCall): ObjectTarget {
  const query = new QueryParams(call.query);
  return { bucket: call.params['bucket_name'], key: query.text('prefix'), versionId: query.versionId() };
}

/** One entry of a listing in the shape the console shows. */
export function bucketObjectOf(entry: ListedObject, details: ObjectDetails | null): BucketObject {
  return {
    name: entry.key,
    size: entry.size,
    last_modified: entry.modified,
    etag: entry.etag,
    version_id: entry.versionId || undefined,
    is_latest: entry.latest,
    is_delete_marker: entry.deleteMarker,
    ...(details && {
      tags: details.tags,
      user_tags: details.tags,
      retention_mode: details.retention?.mode,
      retention_until_date: details.retention?.until,
      legal_hold_status: details.legalHold ?? undefined,
    }),
  };
}

/** The folders of a prefix, then its objects or versions; with `with_metadata` each version also carries tags and lock state. */
const listObjects: Handler = async (call, client): Promise<ListObjectsResponse> => {
  const query = new QueryParams(call.query);
  const bucket = call.params['bucket_name'];
  const { folders, objects } = await client.lister.all(bucket, { prefix: query.text('prefix'), versions: query.flag('with_versions'), folders: !query.flag('recursive') });
  const details = query.flag('with_metadata') ? await client.details.read(bucket, objects) : objects.map(() => null);
  const rows: BucketObject[] = [...folders.map((name) => ({ name, size: 0 })), ...objects.map((entry, index) => bucketObjectOf(entry, details[index]))];
  return { objects: rows, total: rows.length };
};

/** Deletes one object, one version, or a folder with everything below it. */
const deleteObject: Handler = async (call, client) => {
  const query = new QueryParams(call.query);
  const { bucket, key, versionId } = targetOf(call);
  const spec = { key, versionId, recursive: query.flag('recursive') };
  await client.deleter.remove(bucket, [spec], { allVersions: query.flag('all_versions'), nonCurrentOnly: query.flag('non_current_versions'), bypass: query.flag('bypass') });
  return undefined;
};

const deleteMultipleObjects: Handler = async (call, client) => {
  const query = new QueryParams(call.query);
  const files = (call.body ?? []) as DeleteFile[];
  const specs = files.map((file) => ({ key: file.path ?? '', versionId: file.versionID || undefined, recursive: file.recursive ?? false }));
  await client.deleter.remove(call.params['bucket_name'], specs, { allVersions: query.flag('all_versions'), nonCurrentOnly: false, bypass: query.flag('bypass') });
  return undefined;
};

const downloadObject: Handler = async (call, client) => {
  const { bucket, key, versionId } = targetOf(call);
  return (await client.objects.read(bucket, key, versionId)).blob();
};

const downloadMultipleObjects: Handler = (call, client) => client.zip.zip(call.params['bucket_name'], (call.body ?? []) as string[]);

/** A link that anybody can use until it expires, signed by the browser. */
const shareObject: Handler = async (call, client) => {
  const { bucket, key, versionId } = targetOf(call);
  return await client.objects.link(bucket, key, { seconds: ShareExpiry.seconds(new QueryParams(call.query).optional('expires')), versionId });
};

const putObjectLegalHold: Handler = async (call, client) => {
  const { bucket, key, versionId } = targetOf(call);
  await client.objects.setLegalHold(bucket, key, (call.body as PutObjectLegalHoldRequest).status === 'enabled', versionId);
  return undefined;
};

const putObjectRetention: Handler = async (call, client) => {
  const { bucket, key, versionId } = targetOf(call);
  const { mode, expires, governance_bypass } = call.body as PutObjectRetentionRequest;
  const until = new Date(expires);
  if (Number.isNaN(until.getTime())) {
    throw new ApiError(400, `${expires} is not a date`);
  }
  await client.objects.setRetention(bucket, key, { mode: mode === 'compliance' ? 'COMPLIANCE' : 'GOVERNANCE', until: until.toISOString() }, { versionId, bypass: governance_bypass ?? false });
  return undefined;
};

/** The retention goes away; for a governance retention this needs the bypass, which the console always asks for here. */
const deleteObjectRetention: Handler = async (call, client) => {
  const { bucket, key, versionId } = targetOf(call);
  await client.objects.setRetention(bucket, key, undefined, { versionId, bypass: true });
  return undefined;
};

const putObjectTags: Handler = async (call, client) => {
  const { bucket, key, versionId } = targetOf(call);
  await client.objects.setTags(bucket, key, (call.body as PutObjectTagsRequest).tags ?? {}, versionId);
  return undefined;
};

/** Makes a version the current one. */
const putObjectRestore: Handler = async (call, client) => {
  const { bucket, key, versionId } = targetOf(call);
  if (!versionId) {
    throw new ApiError(400, 'Only a version of a versioned bucket can be restored');
  }
  await client.objects.restore(bucket, key, versionId);
  return undefined;
};

/** `content-type` is shown as `Content-Type`, `x-amz-meta-color` as `X-Amz-Meta-Color`. */
function headerCase(name: string): string {
  return name.replace(/(^|-)([a-z])/g, (_match, dash: string, letter: string) => dash + letter.toUpperCase());
}

/** The system headers and the custom metadata of a version, and its tags. */
const getObjectMetadata: Handler = async (call, client): Promise<Metadata> => {
  const { bucket, key } = targetOf(call);
  const versionId = new QueryParams(call.query).versionId('versionID');
  const head = await client.objects.head(bucket, key, versionId);
  const entries: [string, string][] = [...Object.entries(head.headers).filter(([name]) => name !== 'x-amz-tagging-count'), ...Object.entries(head.metadata).map(([name, value]): [string, string] => [`x-amz-meta-${name}`, value])];
  if (Number(head.headers['x-amz-tagging-count']) > 0) {
    entries.push(['x-amz-tagging', new URLSearchParams(await client.objects.tags(bucket, key, versionId)).toString()]);
  }
  return { objectMetadata: Object.fromEntries(entries.map(([name, value]) => [headerCase(name), value])) };
};

/** The operations of the "object" tag of the console API. */
export const objectRoutes: readonly Route[] = [
  { operation: 'DeleteMultipleObjects', method: 'POST', pattern: '/buckets/{bucket_name}/delete-objects', handler: deleteMultipleObjects },
  { operation: 'DeleteObject', method: 'DELETE', pattern: '/buckets/{bucket_name}/objects', handler: deleteObject },
  { operation: 'ListObjects', method: 'GET', pattern: '/buckets/{bucket_name}/objects', handler: listObjects },
  { operation: 'Download Object', method: 'GET', pattern: '/buckets/{bucket_name}/objects/download', handler: downloadObject },
  { operation: 'DownloadMultipleObjects', method: 'POST', pattern: '/buckets/{bucket_name}/objects/download-multiple', handler: downloadMultipleObjects },
  { operation: 'PutObjectLegalHold', method: 'PUT', pattern: '/buckets/{bucket_name}/objects/legalhold', handler: putObjectLegalHold },
  { operation: 'GetObjectMetadata', method: 'GET', pattern: '/buckets/{bucket_name}/objects/metadata', handler: getObjectMetadata },
  { operation: 'PutObjectRestore', method: 'PUT', pattern: '/buckets/{bucket_name}/objects/restore', handler: putObjectRestore },
  { operation: 'DeleteObjectRetention', method: 'DELETE', pattern: '/buckets/{bucket_name}/objects/retention', handler: deleteObjectRetention },
  { operation: 'PutObjectRetention', method: 'PUT', pattern: '/buckets/{bucket_name}/objects/retention', handler: putObjectRetention },
  { operation: 'ShareObject', method: 'GET', pattern: '/buckets/{bucket_name}/objects/share', handler: shareObject },
  { operation: 'PutObjectTags', method: 'PUT', pattern: '/buckets/{bucket_name}/objects/tags', handler: putObjectTags },
  unsupported('BucketsBucketNameObjectsUploadPost', 'POST', '/buckets/{bucket_name}/objects/upload', 'Files are uploaded by the console itself with signed requests, not through this operation'),
];
