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
