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
import { DeleteFile } from '../../../api/models/delete-file';
import { ObjectService } from '../../../api/services/object.service';
import { ObjectRow } from './object-row';

export interface DeleteOptions {
  /** Remove every version of the objects, not just the latest. */
  readonly allVersions: boolean;
  /** Bypass governance-mode retention (needs s3:BypassGovernanceRetention). */
  readonly bypass: boolean;
}

function toDeleteFile(row: ObjectRow): DeleteFile {
  return { path: row.key, versionID: row.versionId, recursive: row.folder };
}

/** Write operations of the object browser that are plain API calls. */
@Injectable({ providedIn: 'root' })
export class ObjectActions {
  private readonly objects = inject(ObjectService);

  /** One row uses DELETE /objects, several use POST /delete-objects (as the React console). */
  async deleteRows(
    bucket: string,
    rows: readonly ObjectRow[],
    options: DeleteOptions,
  ): Promise<void> {
    const [first] = rows;
    if (rows.length === 1 && first) {
      await this.objects.deleteObject({
        bucket_name: bucket,
        prefix: first.key,
        version_id: first.versionId || undefined,
        recursive: first.folder,
        all_versions: options.allVersions,
        bypass: options.bypass,
      });
      return;
    }
    await this.objects.deleteMultipleObjects({
      bucket_name: bucket,
      all_versions: options.allVersions,
      bypass: options.bypass,
      body: rows.map(toDeleteFile),
    });
  }
}
