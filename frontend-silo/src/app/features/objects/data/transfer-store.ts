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
import { Injectable, computed, inject, signal } from '@angular/core';
import {
  EMPTY,
  Observable,
  Subject,
  catchError,
  defer,
  filter,
  finalize,
  ignoreElements,
  mergeMap,
  takeUntil,
  tap,
  throwError,
} from 'rxjs';
import { toApiFailure } from '../../../core/http/api-failure';
import { DownloadService } from './download.service';
import { ObjectRow } from './object-row';
import { lastSegment, uploadKey } from './object-path';
import { UploadService } from './upload.service';

export type TransferKind = 'upload' | 'download';
export type TransferStatus =
  'queued' | 'active' | 'done' | 'failed' | 'cancelled';

export interface Transfer {
  readonly id: string;
  readonly kind: TransferKind;
  readonly label: string;
  readonly status: TransferStatus;
  /** 0..100, or null while the size is unknown (downloads). */
  readonly progress: number | null;
  readonly error: string;
}

/** A file to upload and its folder path relative to the upload location. */
export interface UploadItem {
  readonly file: File;
  readonly relativePath: string;
}

export const MAX_CONCURRENT_TRANSFERS = 3;

type Work = (report: (percent: number) => void) => Observable<unknown>;

/** The transfer queue (React "object manager" panel): uploads and downloads with progress. */
@Injectable({ providedIn: 'root' })
export class TransferStore {
  private readonly uploads = inject(UploadService);
  private readonly downloads = inject(DownloadService);
  private readonly jobs = new Subject<Observable<unknown>>();
  private readonly cancels = new Subject<string>();
  private readonly listState = signal<readonly Transfer[]>([]);
  private sequence = 0;

  readonly transfers = this.listState.asReadonly();
  readonly pending = computed(
    () =>
      this.listState().filter(
        (t) => t.status === 'queued' || t.status === 'active',
      ).length,
  );
  /** Emits whenever a transfer ends, so the listing can refresh. */
  readonly settled$ = new Subject<TransferKind>();

  constructor() {
    this.jobs
      .pipe(mergeMap((job) => job, MAX_CONCURRENT_TRANSFERS))
      .subscribe();
  }

  uploadFiles(
    bucket: string,
    prefix: string,
    items: readonly UploadItem[],
  ): void {
    for (const { file, relativePath } of items) {
      const key = uploadKey(prefix, relativePath, file.name);
      const work: Work = (report) =>
        this.uploads.upload(bucket, key, file).pipe(
          tap(report),
          catchError((error: unknown) =>
            throwError(() => new Error(this.uploads.describeError(error))),
          ),
        );
      this.enqueue('upload', key, work);
    }
  }

  downloadRow(bucket: string, row: ObjectRow): void {
    this.enqueue('download', lastSegment(row.key), () =>
      this.downloads.downloadOne(bucket, row),
    );
  }

  downloadZip(bucket: string, keys: readonly string[]): void {
    this.enqueue('download', `${keys.length} objects (zip)`, () =>
      this.downloads.downloadZip(bucket, keys),
    );
  }

  cancel(id: string): void {
    const status = this.find(id)?.status;
    if (status === 'queued' || status === 'active') {
      this.patch(id, { status: 'cancelled' });
      this.cancels.next(id);
    }
  }

  clearFinished(): void {
    this.listState.update((list) =>
      list.filter((t) => t.status === 'queued' || t.status === 'active'),
    );
  }

  private enqueue(kind: TransferKind, label: string, work: Work): void {
    const id = `transfer-${++this.sequence}`;
    const progress = kind === 'upload' ? 0 : null;
    this.listState.update((list) => [
      ...list,
      { id, kind, label, status: 'queued', progress, error: '' },
    ]);
    this.jobs.next(defer(() => this.run(id, kind, work)));
  }

  private run(id: string, kind: TransferKind, work: Work): Observable<never> {
    if (this.find(id)?.status !== 'queued') {
      return EMPTY;
    }
    this.patch(id, { status: 'active' });
    return work((progress) => this.patch(id, { progress })).pipe(
      takeUntil(this.cancels.pipe(filter((cancelled) => cancelled === id))),
      ignoreElements(),
      catchError((error: unknown) => this.fail(id, error)),
      finalize(() => this.finish(id, kind)),
    );
  }

  private fail(id: string, error: unknown): Observable<never> {
    const failure = toApiFailure(error);
    this.patch(id, {
      status: 'failed',
      error: failure.detail || failure.message,
    });
    return EMPTY;
  }

  private finish(id: string, kind: TransferKind): void {
    if (this.find(id)?.status === 'active') {
      this.patch(id, { status: 'done', progress: 100 });
    }
    this.settled$.next(kind);
  }

  private find(id: string): Transfer | undefined {
    return this.listState().find((t) => t.id === id);
  }

  private patch(id: string, change: Partial<Transfer>): void {
    this.listState.update((list) =>
      list.map((t) => (t.id === id ? { ...t, ...change } : t)),
    );
  }
}
