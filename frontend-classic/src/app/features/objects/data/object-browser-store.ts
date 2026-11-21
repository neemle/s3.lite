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
import {
  DestroyRef,
  Injectable,
  computed,
  inject,
  signal,
} from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { Router } from '@angular/router';
import {
  EMPTY,
  Observable,
  Subject,
  catchError,
  from,
  map,
  switchMap,
  tap,
} from 'rxjs';
import { BucketService } from '../../../api/services/bucket.service';
import { ObjectService } from '../../../api/services/object.service';
import { RedirectPath } from '../../../core/auth/redirect-path';
import { SessionStore } from '../../../core/auth/session-store';
import { toApiFailure } from '../../../core/http/api-failure';
import { ObjectRow, rowFromApi, rowFromSocket } from './object-row';
import { ObjectManagerSocket } from './object-manager-socket';
import { ObjectManagerError, ObjectManagerEvent } from './ws-messages';

export interface ListQuery {
  readonly bucket: string;
  readonly prefix: string;
  /** List every version (REST); otherwise the live websocket listing is used. */
  readonly versions: boolean;
}

export interface ListError {
  readonly message: string;
  readonly detail: string;
}

/** Versioning states for which deleting can target versions. */
const VERSIONED = ['Enabled', 'Suspended'];

/**
 * Server state of the object browser: the listing of one bucket/prefix and the bucket's
 * versioning status. Provided per browser route; UI state (selection, filters) lives in
 * the page component.
 */
@Injectable()
export class ObjectBrowserStore {
  private readonly socket = inject(ObjectManagerSocket);
  private readonly objects = inject(ObjectService);
  private readonly buckets = inject(BucketService);
  private readonly session = inject(SessionStore);
  private readonly router = inject(Router);
  private readonly redirect = inject(RedirectPath);
  private readonly requests = new Subject<ListQuery>();
  private lastQuery: ListQuery | null = null;
  private versioningBucket = '';

  private readonly rowsState = signal<readonly ObjectRow[]>([]);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<ListError | null>(null);
  private readonly versioningState = signal('');

  readonly rows = this.rowsState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly socketStatus = this.socket.status;
  readonly versioned = computed(() =>
    VERSIONED.includes(this.versioningState()),
  );

  constructor() {
    this.requests
      .pipe(
        switchMap((query) => this.run(query)),
        takeUntilDestroyed(inject(DestroyRef)),
      )
      .subscribe();
  }

  /** Start (or switch to) listing `query`. */
  open(query: ListQuery): void {
    this.lastQuery = query;
    this.requests.next(query);
    this.loadVersioning(query.bucket);
  }

  /** List the current location again, e.g. after an upload or delete. */
  refresh(): void {
    if (this.lastQuery) {
      this.requests.next(this.lastQuery);
    }
  }

  private run(query: ListQuery): Observable<unknown> {
    this.rowsState.set([]);
    this.errorState.set(null);
    this.loadingState.set(true);
    const source: Observable<unknown> = query.versions
      ? this.fetchVersions(query)
      : this.stream(query);
    return source.pipe(
      tap({ complete: () => this.loadingState.set(false) }),
      catchError((error: unknown) => this.fail(error)),
    );
  }

  private stream(query: ListQuery): Observable<ObjectManagerEvent> {
    return this.socket.list(query.bucket, query.prefix).pipe(
      tap((event) => {
        if (event.kind === 'reset') {
          this.rowsState.set([]);
          return;
        }
        this.loadingState.set(false);
        const rows = event.items.map((item) => rowFromSocket(item, false));
        this.rowsState.update((current) => [...current, ...rows]);
      }),
    );
  }

  private fetchVersions(query: ListQuery): Observable<readonly ObjectRow[]> {
    const request = this.objects.listObjects({
      bucket_name: query.bucket,
      prefix: query.prefix,
      with_versions: true,
    });
    return from(request).pipe(
      map((response) =>
        (response.objects ?? []).map((object) => rowFromApi(object, true)),
      ),
      tap((rows) => this.rowsState.set(rows)),
    );
  }

  private fail(error: unknown): Observable<never> {
    this.loadingState.set(false);
    if (error instanceof ObjectManagerError) {
      this.handleSocketError(error);
    } else {
      const failure = toApiFailure(error);
      this.errorState.set({ message: failure.message, detail: failure.detail });
    }
    return EMPTY;
  }

  private handleSocketError(error: ObjectManagerError): void {
    if (error.code === 401) {
      this.redirect.remember(this.router.url);
      this.session.expire();
      void this.router.navigate(['/login']);
      return;
    }
    this.errorState.set({ message: error.message, detail: error.detail });
  }

  private applyVersioning(bucket: string, status: string): void {
    if (bucket === this.versioningBucket) {
      this.versioningState.set(status);
    }
  }

  private loadVersioning(bucket: string): void {
    if (bucket === this.versioningBucket) {
      return;
    }
    this.versioningBucket = bucket;
    this.versioningState.set('');
    this.buckets
      .getBucketVersioning({ bucket_name: bucket })
      .then((response) => this.applyVersioning(bucket, response.status ?? ''))
      .catch(() => this.applyVersioning(bucket, ''));
  }
}
