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
import { ReactiveFormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatTooltip } from '@angular/material/tooltip';
import { NotificationService } from '../../../core/layout/notification.service';
import { LDAP_FIELDS } from '../data/idp-fields';
import { IdpForm, buildIdpForm } from '../data/idp-form';
import { LDAP_HELP } from '../data/idp-help';
import { LdapConfigStore } from '../data/ldap-config.store';
import {
  IdpConfirmDialog,
  IdpConfirmDialogData,
} from '../idp-confirm-dialog/idp-confirm-dialog';
import { IdpFieldsForm } from '../idp-fields-form/idp-fields-form';
import { IdpHelpBox } from '../idp-help-box/idp-help-box';
import { IdpValueList } from '../idp-value-list/idp-value-list';

const ENV_LOCKED =
  'Set from LDAP environment variables of this server: cannot be changed in this module.';

/** The Configuration tab of the LDAP page: values, edit, enable / disable and reset. */
@Component({
  selector: 'app-ldap-config-tab',
  imports: [
    IdpFieldsForm,
    IdpHelpBox,
    IdpValueList,
    MatButton,
    MatIcon,
    MatTooltip,
    ReactiveFormsModule,
  ],
  templateUrl: './ldap-config-tab.html',
  styleUrl: './ldap-config-tab.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LdapConfigTab {
  protected readonly store = inject(LdapConfigStore);
  private readonly dialog = inject(MatDialog);
  private readonly notification = inject(NotificationService);

  protected readonly fields = LDAP_FIELDS;
  protected readonly help = LDAP_HELP;
  protected readonly lockedHint = ENV_LOCKED;
  protected readonly editForm = signal<IdpForm | null>(null);
  protected readonly busy = signal(false);

  protected startEdit(): void {
    this.editForm.set(buildIdpForm(this.fields, this.store.state().values));
  }

  protected cancelEdit(): void {
    this.editForm.set(null);
  }

  protected async save(form: IdpForm): Promise<void> {
    if (form.invalid || this.busy()) {
      form.markAllAsTouched();
      return;
    }
    const values = form.getRawValue();
    if (
      await this.run(() => this.store.save(values), 'LDAP configuration saved')
    ) {
      this.editForm.set(null);
    }
  }

  protected async toggleEnabled(): Promise<void> {
    const enable = !this.store.state().enabled;
    const done = enable ? 'LDAP enabled' : 'LDAP disabled';
    await this.run(() => this.store.setEnabled(enable), done);
  }

  protected reset(): void {
    const data: IdpConfirmDialogData = {
      title: 'Reset LDAP configuration',
      message: 'All LDAP settings are removed and the server needs a restart.',
      confirmLabel: 'Reset',
      action: () => this.store.reset(),
    };
    this.dialog
      .open<IdpConfirmDialog, IdpConfirmDialogData, boolean>(IdpConfirmDialog, {
        data,
      })
      .afterClosed()
      .subscribe((done) => {
        if (done) {
          this.editForm.set(null);
          this.notification.info('LDAP configuration reset');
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
