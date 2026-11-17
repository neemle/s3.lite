import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
  output,
} from '@angular/core';
import { COMMA, ENTER } from '@angular/cdk/keycodes';
import { MatChipsModule, MatChipInputEvent } from '@angular/material/chips';
import { MatFormField, MatHint, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { joinCsv, splitCsv } from '../data/field-values';

/** Comma separated list edited as chips (the React CSV multi selector). */
@Component({
  selector: 'app-settings-csv-field',
  imports: [MatChipsModule, MatFormField, MatHint, MatIcon, MatLabel],
  templateUrl: './csv-field.html',
  styleUrl: './csv-field.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class CsvField {
  readonly label = input.required<string>();
  readonly value = input('');
  readonly hint = input('');
  readonly placeholder = input('');
  readonly disabled = input(false);
  readonly valueChange = output<string>();

  protected readonly separators = [ENTER, COMMA];
  protected readonly items = computed(() => splitCsv(this.value()));

  protected add(event: MatChipInputEvent): void {
    const added = splitCsv(event.value);
    event.chipInput.clear();
    if (added.length === 0) {
      return;
    }
    this.valueChange.emit(joinCsv([...new Set([...this.items(), ...added])]));
  }

  protected remove(item: string): void {
    this.valueChange.emit(joinCsv(this.items().filter((it) => it !== item)));
  }
}
