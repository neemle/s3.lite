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
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { ServiceAccountCreds } from '../../../../api/models/service-account-creds';
import { ServiceAccountRequestCreds } from '../../../../api/models/service-account-request-creds';
import { NotificationService } from '../../../../core/layout/notification.service';
import { JsonEditor } from '../../common/json-editor/json-editor';
import { jsonError, prettyJson } from '../../common/json-text';
import { randomString } from '../../common/random-string';
import { AccessKeysStore } from '../access-keys.store';
import { fromLocalInput } from '../expiry';

/** Whom the key is for: nobody named means the signed-in user. */
export interface AccessKeyCreateData {
  readonly user?: string;
}

/** Create an access key (custom keys, policy restriction, expiry); closes with the credentials. */
@Component({
  selector: 'app-access-key-create-dialog',
  imports: [
    FormsModule,
    JsonEditor,
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatFormField,
    MatInput,
    MatLabel,
    MatSlideToggle,
  ],
  templateUrl: './access-key-create-dialog.html',
  styleUrl: './access-key-create-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AccessKeyCreateDialog {
  private readonly store = inject(AccessKeysStore);
  private readonly ref = inject(
    MatDialogRef<AccessKeyCreateDialog, ServiceAccountCreds>,
  );
  private readonly notify = inject(NotificationService);
  private readonly user = inject<AccessKeyCreateData | null>(MAT_DIALOG_DATA, {
    optional: true,
  })?.user;

  protected readonly accessKey = signal(randomString(20));
  protected readonly secretKey = signal(randomString(40));
  protected readonly restricted = signal(false);
  protected readonly policy = signal('');
  protected readonly expiry = signal('');
  protected readonly name = signal('');
  protected readonly description = signal('');
  protected readonly comment = signal('');
  protected readonly saving = signal(false);
  protected readonly valid = computed(
    () => !this.restricted() || jsonError(this.policy()) === null,
  );

  protected async restrict(checked: boolean): Promise<void> {
    this.restricted.set(checked);
    if (!checked || this.policy() !== '') {
      return;
    }
    try {
      this.policy.set(prettyJson(await this.store.userPolicy(this.user)));
    } catch (failure) {
      this.notify.error(failure);
    }
  }

  protected async create(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    try {
      this.ref.close(await this.store.create(this.request(), this.user));
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }

  private request(): ServiceAccountRequestCreds {
    return {
      accessKey: this.accessKey().trim(),
      secretKey: this.secretKey(),
      policy: this.restricted() ? this.policy() : '',
      expiry: fromLocalInput(this.expiry()),
      name: this.name().trim(),
      description: this.description().trim(),
      comment: this.comment().trim(),
    };
  }
}
