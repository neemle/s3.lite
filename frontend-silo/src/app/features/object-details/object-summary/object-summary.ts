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
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
} from '@angular/core';
import { MatChip, MatChipSet } from '@angular/material/chips';
import { BucketObject } from '../../../api/models/bucket-object';
import {
  formatDate,
  hasRealVersion,
  isLegalHoldOn,
  niceBytes,
  timeAgo,
} from '../logic/format';
import { ObjectCapabilities } from '../logic/object-capabilities';

/** Read-only facts about the shown object version (React: the "Object Info" block). */
@Component({
  selector: 'app-object-summary',
  imports: [MatChip, MatChipSet],
  templateUrl: './object-summary.html',
  styleUrl: './object-summary.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectSummary {
  readonly object = input.required<BucketObject>();
  readonly caps = input.required<ObjectCapabilities>();
  readonly versionCount = input(0);
  readonly totalSize = input(0);
  readonly versionSpecific = input(false);

  protected readonly size = computed(() => niceBytes(this.object().size));
  protected readonly totalText = computed(() => niceBytes(this.totalSize()));
  protected readonly modified = computed(() =>
    timeAgo(this.object().last_modified),
  );
  protected readonly modifiedAt = computed(() =>
    formatDate(this.object().last_modified),
  );
  protected readonly tags = computed(() =>
    Object.entries(this.object().tags ?? {}),
  );
  protected readonly legalHold = computed(() =>
    isLegalHoldOn(this.object().legal_hold_status),
  );
  protected readonly retention = computed(
    () => this.object().retention_mode?.toLowerCase() || 'none',
  );
  protected readonly retainUntil = computed(() =>
    formatDate(this.object().retention_until_date),
  );
  protected readonly versioned = computed(() =>
    hasRealVersion(this.object().version_id),
  );
}
