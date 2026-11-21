// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { ListedObject, ListingCursor } from '../s3-xml/listing-xml';
import { ListRequest, PAGE_SIZE, S3Api } from '../signing/s3-api';

/** Everything a listing found, over all its pages. */
export interface FullListing {
  folders: string[];
  objects: ListedObject[];
}

/** Reads a listing to its end, page after page. */
@Injectable({ providedIn: 'root' })
export class ObjectLister {
  private readonly s3 = inject(S3Api);

  /** All entries of the listing. */
  async all(bucket: string, request: Pick<ListRequest, 'prefix' | 'versions' | 'folders'>): Promise<FullListing> {
    const found: FullListing = { folders: [], objects: [] };
    let cursor: ListingCursor | undefined;
    do {
      const page = await this.s3.list(bucket, { ...request, cursor, limit: PAGE_SIZE });
      found.folders.push(...page.folders);
      found.objects.push(...page.objects);
      cursor = page.next;
    } while (cursor);
    return found;
  }
}
