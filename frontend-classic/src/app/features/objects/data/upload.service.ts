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
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';
import { S3Uploader } from '../../../adapter/upload/s3-uploader';
import { ApiError } from '../../../adapter/signing/signed-http';
import { ApiFailure, toApiFailure } from '../../../core/http/api-failure';

/** Percentage 0..100; the stream completes when the server has stored the object. */
export type UploadProgress = number;

/**
 * Uploads a file with signed requests: one PUT for a small file, a multipart upload for a big one (the progress is the share
 * of the bytes sent). Unsubscribing cancels the upload and throws away the parts already stored.
 */
@Injectable({ providedIn: 'root' })
export class UploadService {
  private readonly uploader = inject(S3Uploader);

  upload(bucket: string, key: string, file: File): Observable<UploadProgress> {
    return this.uploader.upload(bucket, key, file);
  }

  /** Message to show for a failed upload (a file that is too large gets a dedicated text, like React). */
  describeError(error: unknown): string {
    if (error instanceof ApiError) {
      return error.code === 'EntityTooLarge'
        ? 'Error - File size too large'
        : error.message;
    }
    const failure: ApiFailure = toApiFailure(error);
    return (
      failure.detail ||
      failure.message ||
      'An error occurred while uploading the file.'
    );
  }
}
