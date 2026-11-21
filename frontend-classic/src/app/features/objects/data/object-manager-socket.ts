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
import { Injectable, inject, signal } from '@angular/core';
import { Observable, catchError, concat, finalize, map, of, tap, throwError } from 'rxjs';
import { toErrorResponse } from '../../../adapter/error-mapping';
import { ObjectPager } from '../../../adapter/objects/object-pager';
import { ListingPage } from '../../../adapter/s3-xml/listing-xml';
import {
  ObjectManagerError,
  ObjectManagerEvent,
  ObjectManagerItem,
} from './ws-messages';

export type SocketStatus = 'closed' | 'connecting' | 'open';

function itemsOf(page: ListingPage): ObjectManagerEvent {
  const folders = page.folders.map((name) => ({
    name,
    last_modified: '',
    size: 0,
    version_id: '',
    delete_flag: false,
    is_latest: true,
  }));
  const objects = page.objects.map(
    (entry): ObjectManagerItem => ({
      name: entry.key,
      last_modified: entry.modified,
      size: entry.size,
      version_id: entry.versionId,
      delete_flag: entry.deleteMarker,
      is_latest: entry.latest,
    }),
  );
  return { kind: 'items', items: [...folders, ...objects] };
}

/** What the store reports for a listing that failed: the answer of the server in the shape of the old socket. */
function toFailure(error: unknown): ObjectManagerError {
  const response = toErrorResponse(error, '');
  const { message, detailedMessage } = response.error as {
    message: string;
    detailedMessage: string;
  };
  return new ObjectManagerError(
    response.status,
    message || 'An error occurred',
    detailedMessage || 'An unknown error occurred.',
  );
}

/**
 * The listing of a folder of a bucket as a stream of chunks, one per page of the S3 listing (it replaces the web socket of
 * the old console backend). `reset` announces a (re)start, then the items follow; the stream completes after the last page.
 */
@Injectable({ providedIn: 'root' })
export class ObjectManagerSocket {
  private readonly pager = inject(ObjectPager);
  private readonly statusState = signal<SocketStatus>('closed');

  readonly status = this.statusState.asReadonly();

  list(bucket: string, prefix: string): Observable<ObjectManagerEvent> {
    const chunks = this.pager.pages(bucket, prefix).pipe(
      map(itemsOf),
      tap(() => this.statusState.set('open')),
    );
    return concat(of<ObjectManagerEvent>({ kind: 'reset' }), chunks).pipe(
      tap({ subscribe: () => this.statusState.set('connecting') }),
      catchError((error: unknown) => throwError(() => toFailure(error))),
      finalize(() => this.statusState.set('closed')),
    );
  }
}
