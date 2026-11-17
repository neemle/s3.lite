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
