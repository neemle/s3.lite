// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { ListedObject } from '../s3-xml/listing-xml';
import { LegalHoldStatus, ObjectRetention } from '../s3-xml/object-config-xml';
import { S3Api } from '../signing/s3-api';
import { S3ObjectApi } from '../signing/s3-object-api';

/** What a listing does not tell about a version: its tags and, in a bucket with object lock, its lock state. */
export interface ObjectDetails {
  tags: Record<string, string>;
  retention: ObjectRetention | null;
  legalHold: LegalHoldStatus | null;
}

/** Reads the details of versions one by one (S3 has no listing that carries them). */
@Injectable({ providedIn: 'root' })
export class ObjectDetailsReader {
  private readonly s3 = inject(S3Api);
  private readonly objects = inject(S3ObjectApi);

  /** The details of the given entries, in the same order; a delete marker has none. */
  async read(bucket: string, entries: readonly ListedObject[]): Promise<(ObjectDetails | null)[]> {
    const locked = (await this.s3.objectLock(bucket)).enabled;
    return Promise.all(entries.map((entry) => (entry.deleteMarker ? Promise.resolve(null) : this.detailsOf(bucket, entry, locked))));
  }

  private async detailsOf(bucket: string, entry: ListedObject, locked: boolean): Promise<ObjectDetails> {
    const versionId = entry.versionId || undefined;
    const [tags, retention, legalHold] = await Promise.all([
      this.objects.tags(bucket, entry.key, versionId),
      locked ? this.objects.retention(bucket, entry.key, versionId) : null,
      locked ? this.objects.legalHold(bucket, entry.key, versionId) : null,
    ]);
    return { tags, retention, legalHold };
  }
}
