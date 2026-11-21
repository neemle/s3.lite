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
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { MatProgressSpinner } from '@angular/material/progress-spinner';
import { RouterLink } from '@angular/router';
import { LoginDetails } from '../../api/models/login-details';
import { AuthService } from '../../api/services/auth.service';
import { NotificationService } from '../../core/layout/notification.service';
import { LoginForm } from '../../features/auth/login-form/login-form';
import { AuthWrapper } from '../../shared/auth-wrapper/auth-wrapper';

/** Public /login page: asks for the login strategy (always the form here), then shows the form. */
@Component({
  selector: 'app-login-page',
  imports: [
    AuthWrapper,
    LoginForm,
    MatButton,
    MatIcon,
    MatProgressSpinner,
    RouterLink,
  ],
  templateUrl: './login-page.html',
  styleUrl: './login-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LoginPage implements OnInit {
  private readonly auth = inject(AuthService);
  private readonly notify = inject(NotificationService);

  protected readonly details = signal<LoginDetails | null>(null);
  protected readonly loading = signal(true);
  protected readonly supported = computed(
    () => this.details()?.loginStrategy === 'form',
  );

  ngOnInit(): void {
    void this.load();
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      this.details.set(await this.auth.loginDetail());
    } catch (error) {
      this.details.set(null);
      this.notify.error(error);
    } finally {
      this.loading.set(false);
    }
  }
}
