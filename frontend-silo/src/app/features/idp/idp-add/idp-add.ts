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
  inject,
  signal,
} from '@angular/core';
import { FormControl, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import { MatError, MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { Router, RouterLink } from '@angular/router';
import { toApiFailure } from '../../../core/http/api-failure';
import { NotificationService } from '../../../core/layout/notification.service';
import { PermissionService } from '../../../core/permissions/permission.service';
import { SCOPES } from '../../../core/permissions/scopes';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../shared/page-header/page-header';
import { IdpConfigService } from '../data/idp-config.service';
import { OPENID_FIELDS } from '../data/idp-fields';
import { buildIdpForm, buildInput } from '../data/idp-form';
import { OPENID_HELP } from '../data/idp-help';
import { IdpFieldsForm } from '../idp-fields-form/idp-fields-form';
import { IdpHelpBox } from '../idp-help-box/idp-help-box';
import { OPENID_BASE } from '../idp-paths';

/** Create an OpenID configuration: a name plus the provider keys. */
@Component({
  selector: 'app-idp-add',
  imports: [
    ErrorBanner,
    IdpFieldsForm,
    IdpHelpBox,
    MatButton,
    MatError,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    PageHeader,
    ReactiveFormsModule,
    RouterLink,
  ],
  templateUrl: './idp-add.html',
  styleUrl: './idp-add.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class IdpAdd {
  private readonly api = inject(IdpConfigService);
  private readonly router = inject(Router);
  private readonly notification = inject(NotificationService);
  protected readonly permissions = inject(PermissionService);

  protected readonly scope = SCOPES.adminConfigUpdate;
  protected readonly listUrl = OPENID_BASE;
  protected readonly fields = OPENID_FIELDS;
  protected readonly help = OPENID_HELP;
  protected readonly form = buildIdpForm(OPENID_FIELDS);
  protected readonly name = new FormControl('', {
    nonNullable: true,
    validators: [Validators.required, Validators.pattern(/^\S+$/)],
  });
  protected readonly busy = signal(false);
  protected readonly error = signal<string | null>(null);

  protected async submit(): Promise<void> {
    if (this.name.invalid || this.form.invalid || this.busy()) {
      this.name.markAsTouched();
      this.form.markAllAsTouched();
      return;
    }
    this.busy.set(true);
    this.error.set(null);
    try {
      const input = buildInput(this.fields, this.form.getRawValue());
      await this.api.create(this.name.value, input);
      this.notification.info(`Configuration ${this.name.value} created`);
      await this.router.navigateByUrl(OPENID_BASE);
    } catch (failure) {
      this.error.set(toApiFailure(failure).message);
      this.busy.set(false);
    }
  }
}
