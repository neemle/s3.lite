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
import { BucketObject } from '../../../api/models/bucket-object';
import { ObjectManagerItem } from './ws-messages';

/** One line of the object table, independent of where the listing came from. */
export interface ObjectRow {
  /** Unique within a listing (the key, plus the version id in versions mode). */
  readonly id: string;
  /** Full object key; folders end with "/". */
  readonly key: string;
  readonly versionId: string;
  readonly lastModified: string;
  readonly size: number;
  readonly folder: boolean;
  readonly deleted: boolean;
  readonly latest: boolean;
}

function rowId(key: string, versionId: string, versions: boolean): string {
  return versions && versionId ? `${key}\u0000${versionId}` : key;
}

/** Without versions mode the version id is dropped so deletes and downloads address the key. */
export function rowFromSocket(
  item: ObjectManagerItem,
  versions: boolean,
): ObjectRow {
  const versionId = versions ? (item.version_id ?? '') : '';
  return {
    id: rowId(item.name, versionId, versions),
    key: item.name,
    versionId,
    lastModified: item.last_modified ?? '',
    size: item.size ?? 0,
    folder: item.name.endsWith('/'),
    deleted: !!item.delete_flag,
    latest: !!item.is_latest,
  };
}

export function rowFromApi(object: BucketObject, versions: boolean): ObjectRow {
  const key = object.name ?? '';
  const versionId = object.version_id ?? '';
  return {
    id: rowId(key, versionId, versions),
    key,
    versionId,
    lastModified: object.last_modified ?? '',
    size: object.size ?? 0,
    folder: key.endsWith('/'),
    deleted: !!object.is_delete_marker,
    latest: !!object.is_latest,
  };
}
