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
import { Observable, from } from 'rxjs';
import { ApiConfiguration } from '../../../api/api-configuration';
import { ObjectService } from '../../../api/services/object.service';
import { clickDownloadLink, saveBlob } from '../../../shared/file-save';
import { ObjectRow } from './object-row';
import { filenameFromDisposition, lastSegment } from './object-path';

/** Above this size the browser downloads the object natively instead of through a blob. */
export const NATIVE_DOWNLOAD_THRESHOLD = 50 * 1024 ** 3;

function pad(value: number): string {
  return String(value).padStart(2, '0');
}

/** `MM-dd-yyyy-HH-mm-ss_files_list.zip`, as in the React console. */
export function zipFileName(now: Date = new Date()): string {
  const date = [now.getMonth() + 1, now.getDate(), now.getFullYear()]
    .map(pad)
    .join('-');
  const time = [now.getHours(), now.getMinutes(), now.getSeconds()]
    .map(pad)
    .join('-');
  return `${date}-${time}_files_list.zip`;
}

/** Single object / prefix download and zip download of a selection. */
@Injectable({ providedIn: 'root' })
export class DownloadService {
  private readonly objects = inject(ObjectService);
  private readonly config = inject(ApiConfiguration);

  /** Downloads one object, version or folder; emits once the file has been handed over. */
  downloadOne(bucket: string, row: ObjectRow): Observable<void> {
    if (row.size > NATIVE_DOWNLOAD_THRESHOLD) {
      return from(Promise.resolve(this.nativeDownload(bucket, row)));
    }
    return from(this.fetchOne(bucket, row));
  }

  /** Downloads several keys as one zip archive. */
  downloadZip(bucket: string, keys: readonly string[]): Observable<void> {
    return from(this.fetchZip(bucket, keys));
  }

  private async fetchOne(bucket: string, row: ObjectRow): Promise<void> {
    const response = await this.objects.downloadObject$Response({
      bucket_name: bucket,
      prefix: row.key,
      version_id: row.versionId || undefined,
    });
    const blob = response.body;
    if (!row.folder && blob.size !== row.size) {
      throw new Error('Unexpected response, download incomplete.');
    }
    const name = filenameFromDisposition(
      response.headers.get('Content-Disposition'),
      lastSegment(row.key),
    );
    saveBlob(blob, name);
  }

  private async fetchZip(
    bucket: string,
    keys: readonly string[],
  ): Promise<void> {
    const blob = await this.objects.downloadMultipleObjects({
      bucket_name: bucket,
      body: [...keys],
    });
    saveBlob(blob, zipFileName());
  }

  private nativeDownload(bucket: string, row: ObjectRow): void {
    const base = `${this.config.rootUrl}/buckets/${encodeURIComponent(bucket)}/objects/download`;
    const version = row.versionId
      ? `&version_id=${encodeURIComponent(row.versionId)}`
      : '';
    clickDownloadLink(
      `${base}?prefix=${encodeURIComponent(row.key)}${version}`,
      lastSegment(row.key),
    );
  }
}
