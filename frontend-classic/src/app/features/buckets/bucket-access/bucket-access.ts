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
  effect,
  inject,
  untracked,
} from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatTooltip } from '@angular/material/tooltip';
import { RouterLink } from '@angular/router';
import { NotificationService } from '../../../core/layout/notification.service';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import {
  AccessRuleDialog,
  AccessRuleDialogData,
} from '../access-rule-dialog/access-rule-dialog';
import { BUCKET_SCOPES, BucketPermissions } from '../bucket-permissions';
import { BucketAccessStore } from '../state/bucket-access-store';
import { BucketDetailStore } from '../state/bucket-detail-store';

/** Access tab: policies and users that reach the bucket, plus anonymous prefix rules. */
@Component({
  selector: 'app-bucket-access',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatIcon,
    MatIconButton,
    MatTooltip,
    RouterLink,
  ],
  providers: [BucketAccessStore],
  templateUrl: './bucket-access.html',
  styleUrl: './bucket-access.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BucketAccess {
  protected readonly store = inject(BucketAccessStore);
  private readonly detail = inject(BucketDetailStore);
  private readonly permissions = inject(BucketPermissions);
  private readonly dialog = inject(MatDialog);
  private readonly notification = inject(NotificationService);

  protected readonly canEditRules = computed(() =>
    this.permissions.allows(this.detail.name(), BUCKET_SCOPES.putPolicy),
  );

  constructor() {
    effect(() => {
      const bucket = this.detail.name();
      if (bucket) {
        untracked(() => void this.store.load(bucket));
      }
    });
  }

  protected addRule(): void {
    const bucket = this.detail.name();
    const data: AccessRuleDialogData = {
      save: async (prefix, access) => {
        await this.store.setRule(bucket, prefix, access);
        await this.detail.reload();
      },
    };
    this.dialog
      .open<AccessRuleDialog, AccessRuleDialogData, boolean>(AccessRuleDialog, {
        data,
        width: '480px',
      })
      .afterClosed()
      .subscribe(
        (saved) => saved && this.notification.info('Access rule saved'),
      );
  }

  protected async removeRule(prefix: string): Promise<void> {
    try {
      await this.store.deleteRule(this.detail.name(), prefix);
      // The header shows the access of the bucket as a whole: private, public or custom.
      await this.detail.reload();
      this.notification.info('Access rule removed');
    } catch (error) {
      this.notification.error(error);
    }
  }
}
