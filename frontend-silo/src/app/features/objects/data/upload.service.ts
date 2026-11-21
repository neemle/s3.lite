// This file is part of MinIO Console Server
// Copyright (c) 2023 MinIO, Inc.
//
// This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty
// of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.
// You should have received a copy of the GNU Affero General Public License along with this program. If not, see
// <http://www.gnu.org/licenses/>.
//
// Modified (AGPL-3.0 section 5(a)): ported from React to Angular and adapted to the s3.lite server by the s3.lite authors,
// last changed 2026-11-21.
// SPDX-License-Identifier: AGPL-3.0-or-later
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
