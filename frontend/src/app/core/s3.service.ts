import { Injectable, inject } from '@angular/core';
import { SessionService } from './session.service';
import { SignedHttp } from './signed-http.service';
import { presignUrl } from './sigv4';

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
export class S3Service {
  private readonly http = inject(SignedHttp);
  private readonly session = inject(SessionService);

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

  /** A link that downloads an object for `seconds` with no further sign in: the browser streams the file itself. */
  async link(bucket: string, key: string, seconds: number): Promise<string> {
    const session = this.session.session();
    if (!session) {
      throw new Error('not signed in');
    }
    return presignUrl({ method: 'GET', url: this.http.url(`/${bucket}/${key}`), credentials: session, region: session.region, service: 's3', expires: seconds });
  }
}
