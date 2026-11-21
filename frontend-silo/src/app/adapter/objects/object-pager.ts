// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';
import { ListingCursor, ListingPage } from '../s3-xml/listing-xml';
import { PAGE_SIZE, S3Api } from '../signing/s3-api';

/** Streams the listing of a folder of a bucket page by page, so the table can fill while the rest is still on its way. */
@Injectable({ providedIn: 'root' })
export class ObjectPager {
  private readonly s3 = inject(S3Api);

  /** Emits each page as it arrives and completes after the last one. Unsubscribing stops the paging. */
  pages(bucket: string, prefix: string): Observable<ListingPage> {
    return new Observable<ListingPage>((subscriber) => {
      const run = async (): Promise<void> => {
        let cursor: ListingCursor | undefined;
        do {
          const page = await this.s3.list(bucket, { prefix, versions: false, folders: true, cursor, limit: PAGE_SIZE });
          subscriber.next(page);
          cursor = page.next;
        } while (cursor && !subscriber.closed);
      };
      run().then(
        () => subscriber.complete(),
        (error: unknown) => subscriber.error(error),
      );
    });
  }
}
