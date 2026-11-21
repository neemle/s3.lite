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
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatProgressBar } from '@angular/material/progress-bar';
import { MatTooltip } from '@angular/material/tooltip';
import { ActivatedRoute, Router, RouterLink } from '@angular/router';
import { ReactiveFormsModule } from '@angular/forms';
import { NotificationService } from '../../../core/layout/notification.service';
import { PermissionService } from '../../../core/permissions/permission.service';
import { SCOPES } from '../../../core/permissions/scopes';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../shared/page-header/page-header';
import { IdpDetailsStore } from '../data/idp-details.store';
import { OPENID_FIELDS } from '../data/idp-fields';
import { IdpForm, buildIdpForm, buildInput } from '../data/idp-form';
import { OPENID_HELP } from '../data/idp-help';
import {
  IdpConfirmDialog,
  IdpConfirmDialogData,
} from '../idp-confirm-dialog/idp-confirm-dialog';
import { IdpFieldsForm } from '../idp-fields-form/idp-fields-form';
import { IdpHelpBox } from '../idp-help-box/idp-help-box';
import { IdpValueList } from '../idp-value-list/idp-value-list';
import { OPENID_BASE, idpDisplayName, isDefaultIdp } from '../idp-paths';

const ENV_LOCKED =
  'Set from OpenID environment variables of this server: cannot be changed in this module.';

/** One OpenID configuration: values, edit, enable / disable and delete. */
@Component({
  selector: 'app-idp-details',
  imports: [
    ErrorBanner,
    IdpFieldsForm,
    IdpHelpBox,
    IdpValueList,
    LoadingState,
    MatButton,
    MatIcon,
    MatProgressBar,
    MatTooltip,
    PageHeader,
    ReactiveFormsModule,
    RouterLink,
  ],
  providers: [IdpDetailsStore],
  templateUrl: './idp-details.html',
  styleUrl: './idp-details.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class IdpDetails implements OnInit {
  protected readonly store = inject(IdpDetailsStore);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly dialog = inject(MatDialog);
  private readonly notification = inject(NotificationService);
  private readonly permissions = inject(PermissionService);

  protected readonly listUrl = OPENID_BASE;
  protected readonly fields = OPENID_FIELDS;
  protected readonly help = OPENID_HELP;
  protected readonly lockedHint = ENV_LOCKED;
  protected readonly name = this.route.snapshot.paramMap.get('idpName') ?? '';
  protected readonly title = idpDisplayName(this.name);
  protected readonly deletable = !isDefaultIdp(this.name);
  protected readonly editForm = signal<IdpForm | null>(null);
  protected readonly busy = signal(false);
  protected readonly canManage = computed(() =>
    this.permissions.can(SCOPES.adminConfigUpdate),
  );

  ngOnInit(): void {
    void this.store.load(this.name);
  }

  protected startEdit(): void {
    this.editForm.set(buildIdpForm(this.fields, this.store.parsed().values));
  }

  protected cancelEdit(): void {
    this.editForm.set(null);
  }

  protected async save(form: IdpForm): Promise<void> {
    if (form.invalid || this.busy()) {
      form.markAllAsTouched();
      return;
    }
    const values = this.store.parsed().values;
    const input = buildInput(this.fields, form.getRawValue(), values);
    if (await this.run(() => this.store.save(input), 'Configuration saved')) {
      this.editForm.set(null);
    }
  }

  protected async toggleEnabled(): Promise<void> {
    const enable = !this.store.parsed().enabled;
    const done = enable ? 'Configuration enabled' : 'Configuration disabled';
    await this.run(() => this.store.setEnabled(enable), done);
  }

  protected remove(): void {
    const data: IdpConfirmDialogData = {
      title: `Delete ${this.title}`,
      message: `Are you sure you want to delete the configuration ${this.title}?`,
      confirmLabel: 'Delete',
      action: () => this.store.remove(),
    };
    this.dialog
      .open<IdpConfirmDialog, IdpConfirmDialogData, boolean>(IdpConfirmDialog, {
        data,
      })
      .afterClosed()
      .subscribe((done) => {
        if (done) {
          this.notification.info(`${this.title} deleted`);
          void this.router.navigateByUrl(OPENID_BASE);
        }
      });
  }

  private async run(
    action: () => Promise<void>,
    done: string,
  ): Promise<boolean> {
    this.busy.set(true);
    try {
      await action();
      this.notification.info(done);
      return true;
    } catch (failure) {
      this.notification.error(failure);
      return false;
    } finally {
      this.busy.set(false);
    }
  }
}
