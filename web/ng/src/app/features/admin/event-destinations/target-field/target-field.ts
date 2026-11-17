import {
  ChangeDetectionStrategy,
  Component,
  input,
  model,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatFormField, MatHint, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { FieldDef } from '../event-target-fields';

/** One configuration key of a notification target; the value is the raw string sent to SetConfig. */
@Component({
  selector: 'app-target-field',
  imports: [
    FormsModule,
    MatFormField,
    MatHint,
    MatInput,
    MatLabel,
    MatOption,
    MatSelect,
    MatSlideToggle,
  ],
  templateUrl: './target-field.html',
  styleUrl: './target-field.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class TargetField {
  readonly field = input.required<FieldDef>();
  readonly value = model('');

  protected toggle(checked: boolean): void {
    this.value.set(checked ? 'on' : 'off');
  }
}
