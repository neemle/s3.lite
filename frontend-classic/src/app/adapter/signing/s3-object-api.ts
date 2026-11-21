// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { DeleteFailure, DeleteObjectsXml, DeleteTarget } from '../s3-xml/delete-objects-xml';
import { LegalHoldStatus, LegalHoldXml, ObjectRetention, RetentionXml, TaggingXml } from '../s3-xml/object-config-xml';
import { CredentialStore } from './credential-store';
import { ApiError, SignedHttp } from './signed-http';
import { encodePath, presignUrl } from './sigv4';

/** What a HEAD of an object tells. */
export interface ObjectHead {
  /** The response headers that describe the object, by the name of the header in lower case. */
  headers: Record<string, string>;
  /** The custom information of the object, by the name without the `x-amz-meta-` prefix. */
  metadata: Record<string, string>;
}

/** The headers of a HEAD the console shows as system metadata. */
const SYSTEM_HEADERS = ['content-type', 'content-encoding', 'content-disposition', 'content-language', 'cache-control', 'expires', 'x-amz-storage-class', 'x-amz-tagging-count'];

const META_PREFIX = 'x-amz-meta-';

/** The longest time a presigned link can live. */
export const MAX_LINK_SECONDS = 7 * 24 * 3600;

/** How long the link a download starts with is good for: the browser begins to fetch it at once. */
export const DOWNLOAD_LINK_SECONDS = 600;

/** How a link to an object behaves. */
export interface LinkOptions {
  seconds: number;
  versionId?: string;
  /** The browser saves the file under this name instead of showing it. */
  saveAs?: string;
}

/** The object level of the S3 API of the server. */
@Injectable({ providedIn: 'root' })
export class S3ObjectApi {
  private readonly http = inject(SignedHttp);
  private readonly session = inject(CredentialStore);

  /** The headers of an object or of one version of it. */
  async head(bucket: string, key: string, versionId?: string): Promise<ObjectHead> {
    const response = await this.http.send('HEAD', `/${bucket}/${key}`, { query: { versionId } });
    const headers: Record<string, string> = {};
    const metadata: Record<string, string> = {};
    response.headers.forEach((value, name) => {
      if (name.startsWith(META_PREFIX)) {
        metadata[name.slice(META_PREFIX.length)] = value;
      } else if (SYSTEM_HEADERS.includes(name)) {
        headers[name] = value;
      }
    });
    return { headers, metadata };
  }

  /** The bytes of an object, for a preview or a zip. */
  async read(bucket: string, key: string, versionId?: string): Promise<Response> {
    return this.http.send('GET', `/${bucket}/${key}`, { query: { versionId } });
  }

  async tags(bucket: string, key: string, versionId?: string): Promise<Record<string, string>> {
    const response = await this.http.send('GET', `/${bucket}/${key}`, { query: { tagging: '', versionId } });
    return TaggingXml.parse(await response.text());
  }

  /** Replaces the tags; no tags at all removes the tag set. */
  async setTags(bucket: string, key: string, tags: Readonly<Record<string, string>>, versionId?: string): Promise<void> {
    if (Object.keys(tags).length === 0) {
      await this.http.send('DELETE', `/${bucket}/${key}`, { query: { tagging: '', versionId } });
      return;
    }
    await this.http.sendXml('PUT', `/${bucket}/${key}`, { query: { tagging: '', versionId }, xml: TaggingXml.build(tags) });
  }

  /** The retention of a version; null when it has none. */
  async retention(bucket: string, key: string, versionId?: string): Promise<ObjectRetention | null> {
    try {
      const response = await this.http.send('GET', `/${bucket}/${key}`, { query: { retention: '', versionId } });
      return RetentionXml.parse(await response.text());
    } catch (error) {
      if (ApiError.hasCode(error, 'NoSuchObjectLockConfiguration')) {
        return null;
      }
      throw error;
    }
  }

  /** Sets the retention; no retention clears it (a governance retention only with the bypass). */
  async setRetention(bucket: string, key: string, retention: ObjectRetention | undefined, options: { versionId?: string; bypass: boolean }): Promise<void> {
    await this.http.sendXml('PUT', `/${bucket}/${key}`, {
      query: { retention: '', versionId: options.versionId },
      xml: RetentionXml.build(retention),
      headers: options.bypass ? { 'x-amz-bypass-governance-retention': 'true' } : undefined,
    });
  }

  async legalHold(bucket: string, key: string, versionId?: string): Promise<LegalHoldStatus> {
    try {
      const response = await this.http.send('GET', `/${bucket}/${key}`, { query: { 'legal-hold': '', versionId } });
      return LegalHoldXml.parse(await response.text());
    } catch (error) {
      if (ApiError.hasCode(error, 'NoSuchObjectLockConfiguration')) {
        return 'OFF';
      }
      throw error;
    }
  }

  async setLegalHold(bucket: string, key: string, on: boolean, versionId?: string): Promise<void> {
    await this.http.sendXml('PUT', `/${bucket}/${key}`, { query: { 'legal-hold': '', versionId }, xml: LegalHoldXml.build(on) });
  }

  /** Deletes up to a thousand objects or versions in one call; what the server refused comes back. */
  async removeMany(bucket: string, targets: readonly DeleteTarget[], bypass: boolean): Promise<DeleteFailure[]> {
    const response = await this.http.sendXml('POST', `/${bucket}`, {
      query: { delete: '' },
      xml: DeleteObjectsXml.build(targets),
      headers: bypass ? { 'x-amz-bypass-governance-retention': 'true' } : undefined,
    });
    return DeleteObjectsXml.parseFailures(await response.text());
  }

  /** Makes a version the current one by copying it over the key. */
  async restore(bucket: string, key: string, versionId: string): Promise<void> {
    const source = `${encodePath(`/${bucket}/${key}`)}?versionId=${encodeURIComponent(versionId)}`;
    await this.http.send('PUT', `/${bucket}/${key}`, { headers: { 'x-amz-copy-source': source } });
  }

  /** A link to an object that works for a while without any sign in: the browser streams the file itself. */
  async link(bucket: string, key: string, options: LinkOptions): Promise<string> {
    const session = this.session.session();
    if (!session) {
      throw new ApiError(401, 'not signed in');
    }
    const query = {
      versionId: options.versionId,
      'response-content-disposition': options.saveAs && `attachment; filename*=UTF-8''${encodeURIComponent(options.saveAs)}`,
    };
    const url = this.http.url(`/${bucket}/${key}`, query);
    return presignUrl({ method: 'GET', url, credentials: session, region: session.region, service: 's3', expires: options.seconds });
  }
}
