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
  effect,
  inject,
  untracked,
} from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { MatTableModule } from '@angular/material/table';
import { MatTab, MatTabGroup } from '@angular/material/tabs';
import { RouterLink } from '@angular/router';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { bucketCan, consoleCan } from '../../common/bucket-access';
import { injectBucketName } from '../../common/bucket-route/bucket-route';
import { BUCKET_ACCESS } from '../../common/bucket-scopes';
import { TabSection } from '../../common/tab-section/tab-section';
import { AccessAuditStore } from '../access-audit.store';

/** Which policies and users are authorised to access the bucket (links to their pages). */
@Component({
  selector: 'app-bucket-access-audit-tab',
  imports: [
    ErrorBanner,
    LoadingState,
    MatIcon,
    MatTab,
    MatTabGroup,
    MatTableModule,
    RouterLink,
    TabSection,
  ],
  providers: [AccessAuditStore],
  templateUrl: './access-audit-tab.html',
  styleUrl: './access-audit-tab.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AccessAuditTab {
  protected readonly store = inject(AccessAuditStore);
  protected readonly bucket = injectBucketName();
  protected readonly canListPolicies = bucketCan(
    this.bucket,
    BUCKET_ACCESS.listPolicies,
  );
  protected readonly canListUsers = bucketCan(
    this.bucket,
    BUCKET_ACCESS.listUsers,
  );
  protected readonly canOpenPolicy = consoleCan(BUCKET_ACCESS.openPolicy);
  protected readonly canOpenUser = consoleCan(BUCKET_ACCESS.openUser);
  protected readonly columns = ['name', 'open'];

  constructor() {
    effect(() => {
      const bucket = this.bucket();
      if (bucket && this.canListPolicies()) {
        untracked(() => void this.store.loadPolicies(bucket));
      }
    });
    effect(() => {
      const bucket = this.bucket();
      if (bucket && this.canListUsers()) {
        untracked(() => void this.store.loadUsers(bucket));
      }
    });
  }
}
