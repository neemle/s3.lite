import { HttpClient, HttpEventType } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable, filter, map } from 'rxjs';
import { ApiConfiguration } from '../../../api/api-configuration';
import { ApiFailure, toApiFailure } from '../../../core/http/api-failure';

/** Percentage 0..100; the stream completes when the server has stored the object. */
export type UploadProgress = number;

const TOO_LARGE = 413;

/**
 * Upload endpoint (`POST /buckets/{bucket}/objects/upload?prefix=<full key>`). It has no
 * operationId in swagger, so the generated client cannot send the multipart body with
 * progress; this wraps HttpClient. Unsubscribing aborts the request.
 */
@Injectable({ providedIn: 'root' })
export class UploadService {
  private readonly http = inject(HttpClient);
  private readonly config = inject(ApiConfiguration);

  upload(bucket: string, key: string, file: File): Observable<UploadProgress> {
    const body = new FormData();
    // The server ignores the field name; the React console uses the file size.
    body.append(String(file.size), file, file.name);
    return this.http
      .post(this.url(bucket, key), body, {
        reportProgress: true,
        observe: 'events',
        responseType: 'text',
      })
      .pipe(
        filter(
          (event) =>
            event.type === HttpEventType.UploadProgress ||
            event.type === HttpEventType.Response,
        ),
        map((event) =>
          this.percent(event.type, 'loaded' in event ? event : null),
        ),
        filter((value): value is number => value !== null),
      );
  }

  /** Message to show for a failed upload (413 gets a dedicated text, like React). */
  describeError(error: unknown): string {
    const failure: ApiFailure = toApiFailure(error);
    if (failure.status === TOO_LARGE) {
      return 'Error - File size too large';
    }
    return (
      failure.detail ||
      failure.message ||
      'An error occurred while uploading the file.'
    );
  }

  private url(bucket: string, key: string): string {
    const base = `${this.config.rootUrl}/buckets/${encodeURIComponent(bucket)}/objects/upload`;
    return `${base}?prefix=${encodeURIComponent(key)}`;
  }

  private percent(
    type: HttpEventType,
    progress: { loaded: number; total?: number } | null,
  ): number | null {
    if (type === HttpEventType.Response) {
      return 100;
    }
    if (!progress?.total) {
      return null;
    }
    return Math.min(99, Math.floor((progress.loaded * 100) / progress.total));
  }
}
