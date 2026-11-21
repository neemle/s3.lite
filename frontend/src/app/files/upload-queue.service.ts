import { Injectable, computed, inject, signal } from '@angular/core';
import { SignedHttp, describeError } from '../core/signed-http.service';

export type UploadState = 'waiting' | 'uploading' | 'done' | 'failed' | 'canceled';

export interface UploadItem {
  id: number;
  bucket: string;
  key: string;
  name: string;
  size: number;
  file: File;
  state: UploadState;
  loaded: number;
  error: string;
}

/** A single upload can be as big as S3 allows for one request; a bigger file needs a multipart upload. */
export const MAX_SINGLE_UPLOAD = 5 * 1024 ** 3;
const CONCURRENCY = 3;

/**
 * The files being sent to the server. Each one is a signed request of its own that reports its progress, so the user sees
 * how far every file is, can cancel it and can try again. The queue outlives the page that started it: the user can go on
 * browsing while the files go.
 */
@Injectable({ providedIn: 'root' })
export class UploadQueue {
  private readonly http = inject(SignedHttp);
  private next = 1;
  private readonly requests = new Map<number, XMLHttpRequest>();

  readonly items = signal<UploadItem[]>([]);
  /** Goes up with every finished upload, for a page that lists the folder the files go to. */
  readonly finished = signal(0);
  readonly active = computed(() => this.items().filter((item) => item.state === 'waiting' || item.state === 'uploading').length);

  add(bucket: string, prefix: string, files: File[]): void {
    const added: UploadItem[] = files.map((file) => ({
      id: this.next++,
      bucket,
      key: prefix + file.name,
      name: file.name,
      size: file.size,
      file,
      state: file.size > MAX_SINGLE_UPLOAD ? 'failed' : 'waiting',
      loaded: 0,
      error: file.size > MAX_SINGLE_UPLOAD ? 'too-big' : '',
    }));
    this.items.update((list) => [...list, ...added]);
    this.pump();
  }

  cancel(id: number): void {
    const request = this.requests.get(id);
    if (request) {
      request.abort();
    } else {
      this.patch(id, { state: 'canceled' });
    }
  }

  retry(id: number): void {
    this.patch(id, { state: 'waiting', loaded: 0, error: '' });
    this.pump();
  }

  clearFinished(): void {
    this.items.update((list) => list.filter((item) => item.state === 'waiting' || item.state === 'uploading'));
  }

  private patch(id: number, change: Partial<UploadItem>): void {
    this.items.update((list) => list.map((item) => (item.id === id ? { ...item, ...change } : item)));
  }

  private pump(): void {
    const running = this.items().filter((item) => item.state === 'uploading').length;
    const waiting = this.items().filter((item) => item.state === 'waiting');
    for (const item of waiting.slice(0, Math.max(0, CONCURRENCY - running))) {
      this.patch(item.id, { state: 'uploading' });
      void this.send(item);
    }
  }

  private async send(item: UploadItem): Promise<void> {
    try {
      const headers = item.file.type ? { 'content-type': item.file.type } : undefined;
      const { url, headers: signed } = await this.http.prepare('PUT', `/${item.bucket}/${item.key}`, { body: item.file, headers });
      await new Promise<void>((resolve, reject) => {
        const request = new XMLHttpRequest();
        this.requests.set(item.id, request);
        request.open('PUT', url.toString());
        for (const [name, value] of Object.entries(signed)) {
          request.setRequestHeader(name, value);
        }
        request.upload.onprogress = (event) => this.patch(item.id, { loaded: event.loaded });
        request.onload = () => (request.status >= 200 && request.status < 300 ? resolve() : reject(describeError(request.status, request.responseText)));
        request.onerror = () => reject(new Error('network'));
        request.onabort = () => reject(new DOMException('canceled', 'AbortError'));
        request.send(item.file);
      });
      this.patch(item.id, { state: 'done', loaded: item.size });
      this.finished.update((count) => count + 1);
    } catch (error) {
      if (error instanceof DOMException && error.name === 'AbortError') {
        this.patch(item.id, { state: 'canceled' });
      } else {
        this.patch(item.id, { state: 'failed', error: error instanceof Error ? error.message : String(error) });
      }
    } finally {
      this.requests.delete(item.id);
      this.pump();
    }
  }
}
