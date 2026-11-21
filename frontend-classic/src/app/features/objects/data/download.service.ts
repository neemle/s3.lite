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
import { Observable, from, map } from 'rxjs';
import { ZipDownloader } from '../../../adapter/objects/zip-downloader';
import { DOWNLOAD_LINK_SECONDS, S3ObjectApi } from '../../../adapter/signing/s3-object-api';
import { clickDownloadLink, saveBlob } from '../../../shared/file-save';
import { ObjectRow } from './object-row';
import { lastSegment } from './object-path';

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

/** Single object download (the browser streams a signed link to disk) and zip download of a selection or a folder. */
@Injectable({ providedIn: 'root' })
export class DownloadService {
  private readonly objects = inject(S3ObjectApi);
  private readonly zip = inject(ZipDownloader);

  /** Downloads one object or version, or a folder as a zip; emits once the file has been handed over. */
  downloadOne(bucket: string, row: ObjectRow): Observable<void> {
    return row.folder
      ? this.downloadZip(bucket, [row.key])
      : from(this.saveByLink(bucket, row));
  }

  /** Downloads several keys as one zip archive; a key that ends in a slash stands for the folder. */
  downloadZip(bucket: string, keys: readonly string[]): Observable<void> {
    return from(this.zip.zip(bucket, keys)).pipe(
      map((blob) => saveBlob(blob, zipFileName())),
    );
  }

  private async saveByLink(bucket: string, row: ObjectRow): Promise<void> {
    const name = lastSegment(row.key);
    const url = await this.objects.link(bucket, row.key, {
      seconds: DOWNLOAD_LINK_SECONDS,
      versionId: row.versionId || undefined,
      saveAs: name,
    });
    clickDownloadLink(url, name);
  }
}
