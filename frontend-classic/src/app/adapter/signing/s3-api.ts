// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors. Taken from the signing code of the console in frontend/.
import { Injectable, inject } from '@angular/core';
import { DefaultRetention, ObjectLockConfiguration, ObjectLockXml, VersioningStatus, VersioningXml } from '../s3-xml/bucket-config-xml';
import { ListingCursor, ListingPage, ListingXml } from '../s3-xml/listing-xml';
import { ApiError, SignedHttp } from './signed-http';

/** What a listing asks for. */
export interface ListRequest {
  prefix: string;
  /** List versions and delete markers instead of the current objects. */
  versions: boolean;
  /** Group the keys below a "folder" (the slash) into one entry; without it every key below the prefix is listed. */
  folders: boolean;
  /** The cursor of the previous page. */
  cursor?: ListingCursor;
  limit: number;
}

/** The page size of the listings of the browser. */
export const PAGE_SIZE = 1000;

/** The bucket level of the S3 API of the server (the object level is `S3ObjectApi`). */
@Injectable({ providedIn: 'root' })
export class S3Api {
  private readonly http = inject(SignedHttp);

  /** Creates a bucket; with `objectLock` the bucket can keep object locks (and is versioned from the start). */
  async createBucket(name: string, objectLock: boolean): Promise<void> {
    await this.http.send('PUT', `/${name}`, { headers: objectLock ? { 'x-amz-bucket-object-lock-enabled': 'true' } : undefined });
  }

  async deleteBucket(name: string): Promise<void> {
    await this.http.send('DELETE', `/${name}`);
  }

  /** One page of objects or of versions. */
  async list(bucket: string, request: ListRequest): Promise<ListingPage> {
    const query = {
      ...(request.versions ? { versions: '' } : { 'list-type': 2 }),
      delimiter: request.folders ? '/' : undefined,
      prefix: request.prefix || undefined,
      'max-keys': request.limit,
      ...request.cursor,
    };
    const response = await this.http.send('GET', `/${bucket}`, { query });
    const text = await response.text();
    return request.versions ? ListingXml.parseVersions(text) : ListingXml.parseObjects(text);
  }

  /** Whether the bucket keeps every version of its objects. */
  async versioning(bucket: string): Promise<VersioningStatus> {
    const response = await this.http.send('GET', `/${bucket}`, { query: { versioning: '' } });
    return VersioningXml.parse(await response.text());
  }

  async setVersioning(bucket: string, enabled: boolean): Promise<void> {
    await this.http.sendXml('PUT', `/${bucket}`, { query: { versioning: '' }, xml: VersioningXml.build(enabled) });
  }

  /** The object lock configuration; a bucket made without object lock has none. */
  async objectLock(bucket: string): Promise<ObjectLockConfiguration> {
    try {
      const response = await this.http.send('GET', `/${bucket}`, { query: { 'object-lock': '' } });
      return ObjectLockXml.parse(await response.text());
    } catch (error) {
      if (ApiError.hasCode(error, 'ObjectLockConfigurationNotFoundError')) {
        return { enabled: false };
      }
      throw error;
    }
  }

  /** Sets the default retention of a bucket that has object lock (without one, only the lock itself is confirmed). */
  async setObjectLock(bucket: string, retention?: DefaultRetention): Promise<void> {
    await this.http.sendXml('PUT', `/${bucket}`, { query: { 'object-lock': '' }, xml: ObjectLockXml.build(retention) });
  }

  /** The access policy of a bucket as JSON; null when it has none. */
  async bucketPolicy(bucket: string): Promise<string | null> {
    try {
      const response = await this.http.send('GET', `/${bucket}`, { query: { policy: '' } });
      return await response.text();
    } catch (error) {
      if (ApiError.hasCode(error, 'NoSuchBucketPolicy')) {
        return null;
      }
      throw error;
    }
  }
}
