// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors. Taken from the signing code of the console in frontend/.
import { Injectable, inject } from '@angular/core';
import { CredentialStore } from './credential-store';
import { EMPTY_PAYLOAD_HASH, UNSIGNED_PAYLOAD, encodeComponent, encodePath, sha256Base64, sha256Hex, signHeaders } from './sigv4';

/** What the server answered when it refused a call. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
    readonly code = '',
  ) {
    super(message);
    this.name = 'ApiError';
  }

  /** Is this the answer of the server with this S3 error code? */
  static hasCode(error: unknown, code: string): boolean {
    return error instanceof ApiError && error.code === code;
  }
}

export type Query = Record<string, string | number | boolean | undefined>;

export interface SendOptions {
  query?: Query;
  headers?: Record<string, string>;
  body?: string | Blob;
  /** The hex SHA-256 of the body when the caller knows it; `UNSIGNED-PAYLOAD` skips the hash of a big body. */
  payloadHash?: string;
  signal?: AbortSignal;
}

/** The files bigger than this are sent with an unsigned payload: hashing needs the whole file in memory. */
export const MAX_HASHED_BODY = 64 * 1024 * 1024;

/** The query as the server canonicalizes it: keys and values encoded, sorted by key. */
export function queryString(query: Query | undefined): string {
  return Object.entries(query ?? {})
    .filter((entry): entry is [string, string | number | boolean] => entry[1] !== undefined)
    .map(([key, value]) => `${encodeComponent(key)}=${encodeComponent(String(value))}`)
    .sort()
    .join('&');
}

/** Reads the reason out of an error answer: JSON `{"error": "..."}` of the admin API or the XML `Error` of S3. */
export function describeError(status: number, text: string): ApiError {
  const body = text.trim();
  if (body.startsWith('{')) {
    try {
      const parsed = JSON.parse(body) as { error?: string; message?: string; code?: string };
      return new ApiError(status, parsed.error ?? parsed.message ?? body, parsed.code ?? '');
    } catch {
      // Not JSON after all.
    }
  }
  if (body.startsWith('<')) {
    const document = new DOMParser().parseFromString(body, 'application/xml');
    const code = document.querySelector('Code')?.textContent ?? '';
    const message = document.querySelector('Message')?.textContent ?? code;
    if (message) {
      return new ApiError(status, message, code);
    }
  }
  return new ApiError(status, body || `the server answered ${status}`);
}

/** Signs a call with the credentials of the session (SigV4, service `s3`) and sends it. */
@Injectable({ providedIn: 'root' })
export class SignedHttp {
  private readonly session = inject(CredentialStore);

  /** The URL of a path on the server, with its query. */
  url(path: string, query?: Query): URL {
    const qs = queryString(query);
    return new URL(this.session.origin() + encodePath(path) + (qs ? `?${qs}` : ''));
  }

  /** The URL and the signed headers of a call: for a transport of the caller's own (an upload that reports its progress). */
  async prepare(method: string, path: string, options: SendOptions = {}): Promise<{ url: URL; headers: Record<string, string> }> {
    const session = this.session.session();
    if (!session) {
      throw new ApiError(401, 'not signed in');
    }
    const url = this.url(path, options.query);
    const headers = await signHeaders({
      method,
      url,
      headers: options.headers,
      payloadHash: options.payloadHash ?? (await this.hashOf(options.body)),
      credentials: session,
      region: session.region,
      service: 's3',
    });
    return { url, headers };
  }

  async send(method: string, path: string, options: SendOptions = {}): Promise<Response> {
    const { url, headers } = await this.prepare(method, path, options);
    const response = await fetch(url, { method, headers, body: options.body, signal: options.signal, cache: 'no-store' });
    if (!response.ok) {
      throw describeError(response.status, await response.text());
    }
    return response;
  }

  /** A call with an XML body: the server wants the checksum of such a body, as the AWS one does. */
  async sendXml(method: string, path: string, options: Omit<SendOptions, 'body'> & { xml: string }): Promise<Response> {
    const checksum = { 'content-type': 'application/xml', 'x-amz-checksum-sha256': await sha256Base64(options.xml), 'x-amz-sdk-checksum-algorithm': 'SHA256' };
    return this.send(method, path, { ...options, body: options.xml, headers: { ...checksum, ...options.headers } });
  }

  /** A call of the admin REST API: JSON in, JSON out. */
  async json<T>(method: string, path: string, options: Omit<SendOptions, 'body'> & { body?: unknown } = {}): Promise<T> {
    const body = options.body === undefined ? undefined : JSON.stringify(options.body);
    const headers = body === undefined ? options.headers : { 'content-type': 'application/json', ...options.headers };
    const response = await this.send(method, path, { ...options, body, headers });
    const text = await response.text();
    return (text ? JSON.parse(text) : undefined) as T;
  }

  private async hashOf(body: string | Blob | undefined): Promise<string> {
    if (body === undefined) {
      return EMPTY_PAYLOAD_HASH;
    }
    if (typeof body === 'string') {
      return sha256Hex(body);
    }
    return body.size > MAX_HASHED_BODY ? UNSIGNED_PAYLOAD : sha256Hex(await body.arrayBuffer());
  }
}
