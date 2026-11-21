// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, InjectionToken, inject } from '@angular/core';
import { Observable } from 'rxjs';
import { MultipartXml, UploadedPart } from '../s3-xml/multipart-xml';
import { SignedHttp } from '../signing/signed-http';
import { XhrPut } from './xhr-put';

const MEBIBYTE = 1024 * 1024;

/** When an upload is cut into parts, how big the parts are and how many go out at once. */
export interface UploadLimits {
  multipartThreshold: number;
  partSize: number;
  parallelParts: number;
  /** S3 takes at most this many parts in one upload. */
  maxParts: number;
}

export const UPLOAD_LIMITS = new InjectionToken<UploadLimits>('upload limits', {
  providedIn: 'root',
  factory: () => ({ multipartThreshold: 100 * MEBIBYTE, partSize: 16 * MEBIBYTE, parallelParts: 3, maxParts: 10_000 }),
});

/** Uploads a file with signed requests and reports the progress: one PUT for a small file, a multipart upload for a big one. */
@Injectable({ providedIn: 'root' })
export class S3Uploader {
  private readonly http = inject(SignedHttp);
  private readonly limits = inject(UPLOAD_LIMITS);

  /** Emits the percentage 0..99 while the bytes go out, then 100 when the server has the object. Unsubscribing cancels the upload. */
  upload(bucket: string, key: string, file: File): Observable<number> {
    return new Observable<number>((subscriber) => {
      const cancel = new AbortController();
      const report = (sent: number): void => subscriber.next(file.size ? Math.min(99, Math.floor((sent * 100) / file.size)) : 0);
      const done = file.size > this.limits.multipartThreshold ? this.uploadParts(bucket, key, file, cancel.signal, report) : this.uploadWhole(bucket, key, file, cancel.signal, report);
      done.then(
        () => {
          subscriber.next(100);
          subscriber.complete();
        },
        (error: unknown) => subscriber.error(error),
      );
      return () => cancel.abort();
    });
  }

  private async uploadWhole(bucket: string, key: string, file: File, signal: AbortSignal, report: (sent: number) => void): Promise<void> {
    const headers = file.type ? { 'content-type': file.type } : undefined;
    const prepared = await this.http.prepare('PUT', `/${bucket}/${key}`, { body: file, headers });
    await new XhrPut({ ...prepared, body: file }, signal).send(report);
  }

  private async uploadParts(bucket: string, key: string, file: File, signal: AbortSignal, report: (sent: number) => void): Promise<void> {
    const path = `/${bucket}/${key}`;
    const created = await this.http.send('POST', path, { query: { uploads: '' }, headers: file.type ? { 'content-type': file.type } : undefined, signal });
    const uploadId = MultipartXml.parseUploadId(await created.text());
    const stop = new AbortController();
    signal.addEventListener('abort', () => stop.abort(), { once: true });
    try {
      const parts = await this.sendParts(path, uploadId, file, stop.signal, report);
      // No checksum header here: on this call it would be the checksum of the whole object, not of the body.
      await this.http.send('POST', path, { query: { uploadId }, body: MultipartXml.buildComplete(parts), headers: { 'content-type': 'application/xml' }, signal });
    } catch (error) {
      stop.abort();
      // The parts already stored take room on the server: the upload is thrown away, whatever the reason it failed.
      await this.http.send('DELETE', path, { query: { uploadId } }).catch(() => undefined);
      throw error;
    }
  }

  private async sendParts(path: string, uploadId: string, file: File, signal: AbortSignal, report: (sent: number) => void): Promise<UploadedPart[]> {
    const size = Math.max(this.limits.partSize, Math.ceil(file.size / this.limits.maxParts));
    const count = Math.ceil(file.size / size);
    const sent = new Array<number>(count).fill(0);
    const parts: UploadedPart[] = [];
    let next = 0;
    const worker = async (): Promise<void> => {
      while (next < count) {
        const index = next++;
        const body = file.slice(index * size, (index + 1) * size);
        const prepared = await this.http.prepare('PUT', path, { query: { partNumber: index + 1, uploadId }, body });
        const etag = await new XhrPut({ ...prepared, body }, signal).send((loaded) => {
          sent[index] = loaded;
          report(sent.reduce((total, part) => total + part, 0));
        });
        parts.push({ number: index + 1, etag });
      }
    };
    await Promise.all(Array.from({ length: Math.min(this.limits.parallelParts, count) }, worker));
    return parts;
  }
}
