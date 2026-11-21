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
import { ChangeDetectionStrategy, Component, input } from '@angular/core';
import { FormControl, ReactiveFormsModule } from '@angular/forms';
import {
  MatError,
  MatFormField,
  MatHint,
  MatLabel,
} from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { IdpField } from '../data/idp-fields';
import { IdpForm } from '../data/idp-form';

/** The inputs of an IDP configuration form; the host owns the <form> and the submit button. */
@Component({
  selector: 'app-idp-fields-form',
  imports: [
    MatError,
    MatFormField,
    MatHint,
    MatInput,
    MatLabel,
    MatSlideToggle,
    ReactiveFormsModule,
  ],
  templateUrl: './idp-fields-form.html',
  styleUrl: './idp-fields-form.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class IdpFieldsForm {
  readonly fields = input.required<readonly IdpField[]>();
  readonly form = input.required<IdpForm>();

  protected control(key: string): FormControl<string> {
    return this.form().controls[key];
  }

  protected isOn(key: string): boolean {
    return this.control(key).value === 'on';
  }

  protected setToggle(key: string, on: boolean): void {
    const control = this.control(key);
    control.setValue(on ? 'on' : 'off');
    control.markAsDirty();
  }
}
