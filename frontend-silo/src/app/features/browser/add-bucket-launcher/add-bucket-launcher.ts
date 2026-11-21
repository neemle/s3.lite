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
import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { MatDialog } from '@angular/material/dialog';
import { ActivatedRoute, Router } from '@angular/router';
import { NotificationService } from '../../../core/layout/notification.service';
import { CreateBucketDialog } from '../../../shared/create-bucket-dialog/create-bucket-dialog';

/**
 * Route `browser/add-bucket`: opens the shared create-bucket dialog over the bucket list and
 * returns to `browser` when it closes.
 */
@Component({
  selector: 'app-add-bucket-launcher',
  template: '',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AddBucketLauncher {
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly route = inject(ActivatedRoute);
  private readonly notification = inject(NotificationService);

  constructor() {
    this.dialog
      .open<CreateBucketDialog, void, string>(CreateBucketDialog, {
        width: '560px',
      })
      .afterClosed()
      .subscribe((name) => {
        if (name) {
          this.notification.info(`Bucket ${name} created`);
        }
        void this.router.navigate(['..'], { relativeTo: this.route });
      });
  }
}
