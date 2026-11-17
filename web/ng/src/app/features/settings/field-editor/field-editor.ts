import {
  ChangeDetectionStrategy,
  Component,
  input,
  output,
} from '@angular/core';
import {
  MatFormField,
  MatHint,
  MatLabel,
  MatSuffix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { MatTooltip } from '@angular/material/tooltip';
import { EnvOverride } from '../../../api/models/env-override';
import { CsvField } from '../csv-field/csv-field';
import { FieldDef } from '../data/field-defs';

/** One generated form control; fields fixed by an environment variable are read-only. */
@Component({
  selector: 'app-settings-field-editor',
  imports: [
    CsvField,
    MatFormField,
    MatHint,
    MatIcon,
    MatInput,
    MatLabel,
    MatSlideToggle,
    MatSuffix,
    MatTooltip,
  ],
  templateUrl: './field-editor.html',
  styleUrl: './field-editor.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class FieldEditor {
  readonly field = input.required<FieldDef>();
  readonly value = input('');
  readonly override = input<EnvOverride | undefined>(undefined);
  readonly disabled = input(false);
  readonly valueChange = output<string>();

  protected onInput(event: Event): void {
    this.valueChange.emit((event.target as HTMLInputElement).value);
  }

  protected inputType(field: FieldDef): string {
    return field.kind === 'text' ? 'text' : field.kind;
  }
}
