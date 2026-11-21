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
import { LogSearch$Params } from '../../../api/fn/logging/log-search';
import { LoggingService } from '../../../api/services/logging.service';
import { ApiFailure, toApiFailure } from '../../../core/http/api-failure';
import {
  AuditFilters,
  AuditRecord,
  EMPTY_FILTERS,
  filterParams,
  parseAuditResults,
} from './audit-log';

export const AUDIT_PAGE_SIZE = 100;

export interface AuditRange {
  readonly label: string;
  /** Seconds back from now; 0 means any time. */
  readonly seconds: number;
}

export const AUDIT_RANGES: readonly AuditRange[] = [
  { label: 'Any time', seconds: 0 },
  { label: 'Last hour', seconds: 3600 },
  { label: 'Last 24 hours', seconds: 86400 },
  { label: 'Last 7 days', seconds: 7 * 86400 },
  { label: 'Last 30 days', seconds: 30 * 86400 },
];

/** The server answers these when no audit log store is configured. */
const MISSING_INTEGRATION = [404, 501, 503];

/** State of the audit log search (GET /logs/search); provided by the audit page. */
@Injectable()
export class AuditStore {
  private readonly api = inject(LoggingService);
  private nextPage = 0;

  private readonly recordsState = signal<readonly AuditRecord[]>([]);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<string | null>(null);
  private readonly unavailableState = signal(false);
  private readonly moreState = signal(false);

  readonly records = this.recordsState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly unavailable = this.unavailableState.asReadonly();
  readonly hasMore = this.moreState.asReadonly();

  readonly filters = signal<AuditFilters>(EMPTY_FILTERS);
  readonly range = signal(AUDIT_RANGES[0].seconds);
  readonly newestFirst = signal(true);

  /** Runs the search from the first page. */
  search(): Promise<void> {
    this.nextPage = 0;
    this.recordsState.set([]);
    return this.fetchPage();
  }

  loadMore(): Promise<void> {
    return this.fetchPage();
  }

  private async fetchPage(): Promise<void> {
    this.loadingState.set(true);
    this.errorState.set(null);
    try {
      const response = await this.api.logSearch(this.query());
      const page = parseAuditResults(response.results);
      this.recordsState.update((all) => [...all, ...page]);
      this.moreState.set(page.length === AUDIT_PAGE_SIZE);
      this.nextPage++;
    } catch (error) {
      this.fail(toApiFailure(error));
    } finally {
      this.loadingState.set(false);
    }
  }

  private fail(failure: ApiFailure): void {
    this.moreState.set(false);
    if (MISSING_INTEGRATION.includes(failure.status)) {
      this.unavailableState.set(true);
    } else {
      this.errorState.set(failure.message);
    }
  }

  private query(): LogSearch$Params {
    const seconds = this.range();
    return {
      fp: filterParams(this.filters()),
      pageSize: AUDIT_PAGE_SIZE,
      pageNo: this.nextPage,
      order: this.newestFirst() ? ('timeDesc' as const) : ('timeAsc' as const),
      timeStart:
        seconds > 0
          ? new Date(Date.now() - seconds * 1000).toISOString()
          : undefined,
    };
  }
}
