// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { ListedObject } from '../s3-xml/listing-xml';

/** An entry of a listing for tests; the parts that matter to a test are given, the rest is filled in. */
export function listed(key: string, extra: Partial<ListedObject> = {}): ListedObject {
  return { key, versionId: '', latest: true, deleteMarker: false, size: 1, modified: '2026-01-01T00:00:00Z', etag: 'e', ...extra };
}
