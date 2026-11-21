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
  MatFormField,
  MatLabel,
  MatPrefix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatProgressBar } from '@angular/material/progress-bar';
import { Router } from '@angular/router';
import { Authenticator } from '../../../core/auth/authenticator';
import { RedirectPath } from '../../../core/auth/redirect-path';
import { NotificationService } from '../../../core/layout/notification.service';

/** Access key and secret key login. */
@Component({
  selector: 'app-login-form',
  imports: [
    FormsModule,
    MatButton,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatPrefix,
    MatProgressBar,
  ],
  templateUrl: './login-form.html',
  styleUrl: './login-form.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LoginForm {
  private readonly authenticator = inject(Authenticator);
  private readonly router = inject(Router);
  private readonly redirect = inject(RedirectPath);
  private readonly notify = inject(NotificationService);

  protected readonly accessKey = signal('');
  protected readonly secretKey = signal('');
  protected readonly sending = signal(false);
  protected readonly canSubmit = computed(
    () => !this.sending() && !!this.accessKey() && !!this.secretKey(),
  );

  protected async submit(): Promise<void> {
    if (!this.canSubmit()) {
      return;
    }
    this.sending.set(true);
    try {
      await this.authenticator.login({
        accessKey: this.accessKey(),
        secretKey: this.secretKey(),
      });
      await this.router.navigateByUrl(this.redirect.consume());
    } catch (error) {
      this.notify.error(error);
    } finally {
      this.sending.set(false);
    }
  }
}
