// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors. Taken from the signing code of the console in frontend/.
import { Injectable, inject } from '@angular/core';
import { CredentialStore } from './credential-store';
import { SignedHttp } from './signed-http';
import { encodePath, presignUrl, sha256Base64 } from './sigv4';

export interface BucketInfo {
  name: string;
  created: Date | null;
}

export interface ObjectInfo {
  key: string;
  size: number;
  modified: Date | null;
  etag: string;
  storageClass: string;
}

export interface Listing {
  /** The "folders": the common prefixes below the prefix, each ending in a slash. */
  folders: string[];
  objects: ObjectInfo[];
  /** The token of the next page, when the listing is cut. */
  next?: string;
}

/** What a HEAD of an object tells. */
export interface ObjectHead {
  contentType: string;
  size: number;
  etag: string;
  modified: Date | null;
  storageClass: string;
  versionId: string;
  /** The custom information of the object, by the name without the `x-amz-meta-` prefix. */
  metadata: Record<string, string>;
}

/** One version of an object, or the delete marker that hides it. */
export interface ObjectVersion {
  key: string;
  versionId: string;
  latest: boolean;
  deleteMarker: boolean;
  size: number;
  modified: Date | null;
  etag: string;
}

export const PAGE_SIZE = 200;

function parse(text: string): Document {
  return new DOMParser().parseFromString(text, 'application/xml');
}

function child(parent: Element, name: string): string {
  return parent.getElementsByTagName(name)[0]?.textContent ?? '';
}

function toDate(text: string): Date | null {
  const date = new Date(text);
  return text && !Number.isNaN(date.getTime()) ? date : null;
}

/** The buckets of a ListAllMyBuckets answer. */
export function parseBuckets(text: string): BucketInfo[] {
  return Array.from(parse(text).getElementsByTagName('Bucket'), (bucket) => ({ name: child(bucket, 'Name'), created: toDate(child(bucket, 'CreationDate')) }));
}

/** The folders and objects of a ListObjectsV2 answer. */
export function parseListing(text: string): Listing {
  const document = parse(text);
  const folders = Array.from(document.getElementsByTagName('CommonPrefixes'), (prefix) => child(prefix, 'Prefix'));
  const objects = Array.from(document.getElementsByTagName('Contents'), (entry) => ({
    key: child(entry, 'Key'),
    size: Number(child(entry, 'Size')) || 0,
    modified: toDate(child(entry, 'LastModified')),
    etag: child(entry, 'ETag').replaceAll('"', ''),
    storageClass: child(entry, 'StorageClass'),
  }));
  const truncated = document.getElementsByTagName('IsTruncated')[0]?.textContent === 'true';
  const next = document.getElementsByTagName('NextContinuationToken')[0]?.textContent ?? undefined;
  return { folders, objects, next: truncated ? next : undefined };
}

/** The versions and delete markers of a ListObjectVersions answer, newest first. */
export function parseVersions(text: string): ObjectVersion[] {
  const document = parse(text);
  const read = (entry: Element, deleteMarker: boolean): ObjectVersion => ({
    key: child(entry, 'Key'),
    versionId: child(entry, 'VersionId'),
    latest: child(entry, 'IsLatest') === 'true',
    deleteMarker,
    size: Number(child(entry, 'Size')) || 0,
    modified: toDate(child(entry, 'LastModified')),
    etag: child(entry, 'ETag').replaceAll('"', ''),
  });
  return [
    ...Array.from(document.getElementsByTagName('Version'), (entry) => read(entry, false)),
    ...Array.from(document.getElementsByTagName('DeleteMarker'), (entry) => read(entry, true)),
  ].sort((a, b) => (b.modified?.getTime() ?? 0) - (a.modified?.getTime() ?? 0));
}

/** The name of an object below a prefix, for a listing. */
export function baseName(key: string): string {
  const trimmed = key.endsWith('/') ? key.slice(0, -1) : key;
  return trimmed.slice(trimmed.lastIndexOf('/') + 1);
}

/** The prefix one level up: `a/b/` is `a/`, `a/` is empty. */
export function parentPrefix(prefix: string): string {
  const trimmed = prefix.endsWith('/') ? prefix.slice(0, -1) : prefix;
  const slash = trimmed.lastIndexOf('/');
  return slash < 0 ? '' : trimmed.slice(0, slash + 1);
}

/** The S3 API of the server, as the browser of objects needs it. */
@Injectable({ providedIn: 'root' })
export class S3Api {
  private readonly http = inject(SignedHttp);
  private readonly session = inject(CredentialStore);

  async listBuckets(): Promise<BucketInfo[]> {
    const response = await this.http.send('GET', '/');
    return parseBuckets(await response.text());
  }

  async createBucket(name: string): Promise<void> {
    await this.http.send('PUT', `/${name}`);
  }

  async deleteBucket(name: string): Promise<void> {
    await this.http.send('DELETE', `/${name}`);
  }

  async list(bucket: string, prefix: string, token?: string): Promise<Listing> {
    const response = await this.http.send('GET', `/${bucket}`, {
      query: { 'list-type': 2, delimiter: '/', prefix: prefix || undefined, 'max-keys': PAGE_SIZE, 'continuation-token': token },
    });
    return parseListing(await response.text());
  }

  async head(bucket: string, key: string): Promise<ObjectHead> {
    const response = await this.http.send('HEAD', `/${bucket}/${key}`);
    const metadata: Record<string, string> = {};
    response.headers.forEach((value, name) => {
      if (name.startsWith('x-amz-meta-')) {
        metadata[name.slice('x-amz-meta-'.length)] = value;
      }
    });
    return {
      contentType: response.headers.get('content-type') ?? '',
      size: Number(response.headers.get('content-length')) || 0,
      etag: (response.headers.get('etag') ?? '').replaceAll('"', ''),
      modified: toDate(response.headers.get('last-modified') ?? ''),
      storageClass: response.headers.get('x-amz-storage-class') ?? 'STANDARD',
      versionId: response.headers.get('x-amz-version-id') ?? '',
      metadata,
    };
  }

  /** Copies an object inside a bucket; with a delete of the old one it is a rename. */
  /** Copies an object, or one version of it when the version is given, to another key of the bucket. */
  async copy(bucket: string, from: string, to: string, versionId?: string): Promise<void> {
    const source = encodePath(`/${bucket}/${from}`) + (versionId ? `?versionId=${encodeURIComponent(versionId)}` : '');
    await this.http.send('PUT', `/${bucket}/${to}`, { headers: { 'x-amz-copy-source': source } });
  }

  /** Every version and delete marker of one object. */
  async versions(bucket: string, key: string): Promise<ObjectVersion[]> {
    const response = await this.http.send('GET', `/${bucket}`, { query: { versions: '', prefix: key } });
    return parseVersions(await response.text()).filter((version) => version.key === key);
  }

  /** The files of a folder whose newest version is a delete marker: they are gone from the list but can be brought back. */
  async deletedIn(bucket: string, prefix: string): Promise<ObjectVersion[]> {
    const response = await this.http.send('GET', `/${bucket}`, { query: { versions: '', prefix, delimiter: '/' } });
    return parseVersions(await response.text()).filter((version) => version.deleteMarker && version.latest && version.key !== prefix);
  }

  /** Deletes one version for good; for a delete marker, it takes the marker away. */
  async deleteVersion(bucket: string, key: string, versionId: string): Promise<void> {
    await this.http.send('DELETE', `/${bucket}/${key}`, { query: { versionId } });
  }

  /** Whether the bucket keeps every version of its objects. */
  async versioning(bucket: string): Promise<'Enabled' | 'Suspended' | ''> {
    const response = await this.http.send('GET', `/${bucket}`, { query: { versioning: '' } });
    const status = parse(await response.text()).getElementsByTagName('Status')[0]?.textContent ?? '';
    return status === 'Enabled' || status === 'Suspended' ? status : '';
  }

  async setVersioning(bucket: string, enabled: boolean): Promise<void> {
    const body = `<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>${enabled ? 'Enabled' : 'Suspended'}</Status></VersioningConfiguration>`;
    await this.http.send('PUT', `/${bucket}`, { query: { versioning: '' }, body, headers: { 'content-type': 'application/xml' } });
  }

  /** The lifecycle configuration of a bucket as XML; an empty text when it has none. */
  async lifecycle(bucket: string): Promise<string> {
    try {
      const response = await this.http.send('GET', `/${bucket}`, { query: { lifecycle: '' } });
      return await response.text();
    } catch (error) {
      if ((error as { status?: number }).status === 404) {
        return '';
      }
      throw error;
    }
  }

  async setLifecycle(bucket: string, xml: string): Promise<void> {
    // The server wants a checksum of the body for this call, as the AWS one does.
    await this.http.send('PUT', `/${bucket}`, { query: { lifecycle: '' }, body: xml, headers: { 'content-type': 'application/xml', 'x-amz-checksum-sha256': await sha256Base64(xml), 'x-amz-sdk-checksum-algorithm': 'SHA256' } });
  }

  async deleteLifecycle(bucket: string): Promise<void> {
    await this.http.send('DELETE', `/${bucket}`, { query: { lifecycle: '' } });
  }

  /** The access policy of a bucket as JSON; null when it has none. */
  async bucketPolicy(bucket: string): Promise<string | null> {
    try {
      const response = await this.http.send('GET', `/${bucket}`, { query: { policy: '' } });
      return await response.text();
    } catch (error) {
      if ((error as { status?: number }).status === 404) {
        return null;
      }
      throw error;
    }
  }

  async setBucketPolicy(bucket: string, json: string): Promise<void> {
    await this.http.send('PUT', `/${bucket}`, { query: { policy: '' }, body: json, headers: { 'content-type': 'application/json' } });
  }

  async deleteBucketPolicy(bucket: string): Promise<void> {
    await this.http.send('DELETE', `/${bucket}`, { query: { policy: '' } });
  }

  /** The bytes of an object, for a preview. */
  async read(bucket: string, key: string): Promise<Blob> {
    const response = await this.http.send('GET', `/${bucket}/${key}`);
    return response.blob();
  }

  async put(bucket: string, key: string, body: Blob | string, contentType?: string): Promise<void> {
    const type = contentType || (typeof body === 'string' ? undefined : body.type) || undefined;
    await this.http.send('PUT', `/${bucket}/${key}`, { body, headers: type ? { 'content-type': type } : undefined });
  }

  /** A "folder" is an empty object whose key ends in a slash. */
  async createFolder(bucket: string, prefix: string): Promise<void> {
    await this.put(bucket, prefix.endsWith('/') ? prefix : `${prefix}/`, '');
  }

  async delete(bucket: string, key: string): Promise<void> {
    await this.http.send('DELETE', `/${bucket}/${key}`);
  }

  /** Every key below a prefix (the objects of a folder and of the folders in it), for a delete of a folder. */
  async keysBelow(bucket: string, prefix: string): Promise<string[]> {
    const keys: string[] = [];
    let token: string | undefined;
    do {
      const response = await this.http.send('GET', `/${bucket}`, { query: { 'list-type': 2, prefix, 'max-keys': 1000, 'continuation-token': token } });
      const page = parseListing(await response.text());
      keys.push(...page.objects.map((entry) => entry.key));
      token = page.next;
    } while (token);
    return keys;
  }

  /**
   * A link to an object that works for `seconds` with no further sign in: the browser streams the file itself. With a file
   * name the link makes the browser save the file under that name instead of showing it.
   */
  async link(bucket: string, key: string, seconds: number, saveAs?: string, versionId?: string): Promise<string> {
    const session = this.session.session();
    if (!session) {
      throw new Error('not signed in');
    }
    const query: Record<string, string> = {};
    if (saveAs) {
      query['response-content-disposition'] = `attachment; filename*=UTF-8''${encodeURIComponent(saveAs)}`;
    }
    if (versionId) {
      query['versionId'] = versionId;
    }
    return presignUrl({ method: 'GET', url: this.http.url(`/${bucket}/${key}`, query), credentials: session, region: session.region, service: 's3', expires: seconds });
  }
}
