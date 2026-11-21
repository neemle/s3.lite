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
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatTableModule } from '@angular/material/table';
import { MatTooltip } from '@angular/material/tooltip';
import { AccessRule } from '../../../../api/models/access-rule';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { bucketCan } from '../../common/bucket-access';
import { injectBucketName } from '../../common/bucket-route/bucket-route';
import { BUCKET_ACCESS } from '../../common/bucket-scopes';
import { confirmAction } from '../../../../shared/confirm-dialog/confirm-dialog-opener';
import { TabSection } from '../../common/tab-section/tab-section';
import {
  AccessRuleDialog,
  AccessRuleDialogData,
} from '../access-rule-dialog/access-rule-dialog';
import {
  ACCESS_LEVELS,
  AccessLevel,
  AccessRulesStore,
} from '../access-rules.store';

function asLevel(access: string | undefined): AccessLevel {
  return ACCESS_LEVELS.find((level) => level === access) ?? 'readonly';
}

/** Anonymous access rules per prefix: list, add, edit, delete. */
@Component({
  selector: 'app-bucket-access-rules-tab',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatIcon,
    MatIconButton,
    MatTableModule,
    MatTooltip,
    TabSection,
  ],
  providers: [AccessRulesStore],
  templateUrl: './access-rules-tab.html',
  styleUrl: './access-rules-tab.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AccessRulesTab {
  protected readonly store = inject(AccessRulesStore);
  private readonly dialog = inject(MatDialog);
  private readonly notify = inject(NotificationService);
  protected readonly bucket = injectBucketName();
  protected readonly canRead = bucketCan(this.bucket, BUCKET_ACCESS.readRules);
  protected readonly canAdd = bucketCan(this.bucket, BUCKET_ACCESS.addRule);
  protected readonly canEdit = bucketCan(this.bucket, BUCKET_ACCESS.editRule);
  protected readonly canDelete = bucketCan(
    this.bucket,
    BUCKET_ACCESS.deleteRule,
  );
  protected readonly columns = ['prefix', 'access', 'actions'];

  constructor() {
    effect(() => {
      const bucket = this.bucket();
      if (bucket && this.canRead()) {
        untracked(() => void this.store.load(bucket));
      }
    });
  }

  protected add(): void {
    this.openDialog(null, 'readonly');
  }

  protected edit(rule: AccessRule): void {
    this.openDialog(rule.prefix ?? '', asLevel(rule.access));
  }

  private openDialog(prefix: string | null, access: AccessLevel): void {
    const save = (p: string, a: AccessLevel) =>
      this.store.save(this.bucket(), p, a);
    const data: AccessRuleDialogData = { prefix, access, save };
    this.dialog.open(AccessRuleDialog, { data, width: '480px' });
  }

  protected async remove(rule: AccessRule): Promise<void> {
    const prefix = rule.prefix ?? '';
    const confirmed = await confirmAction(this.dialog, {
      title: 'Delete Access Rule',
      message: `Are you sure you want to delete the access rule for prefix "${prefix || '/'}"?`,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.store.remove(this.bucket(), prefix);
      this.notify.info('Access rule deleted');
    } catch (failure) {
      this.notify.error(failure);
    }
  }
}
