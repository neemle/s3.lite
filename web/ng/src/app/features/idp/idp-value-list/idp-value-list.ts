import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
} from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { MatTooltip } from '@angular/material/tooltip';
import { IdpField, IdpValues } from '../data/idp-fields';

interface ValueRow {
  readonly key: string;
  readonly label: string;
  readonly text: string;
  readonly envName: string | undefined;
}

/** Read-only label/value grid of a configuration; keys set from the environment are marked. */
@Component({
  selector: 'app-idp-value-list',
  imports: [MatIcon, MatTooltip],
  templateUrl: './idp-value-list.html',
  styleUrl: './idp-value-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class IdpValueList {
  readonly fields = input.required<readonly IdpField[]>();
  readonly values = input.required<IdpValues>();
  readonly overrides = input<IdpValues>({});

  protected readonly rows = computed<ValueRow[]>(() =>
    this.fields()
      .filter((field) => !field.editOnly)
      .map((field) => ({
        key: field.key,
        label: field.label,
        text: this.text(field),
        envName: this.overrides()[field.key],
      })),
  );

  private text(field: IdpField): string {
    const value = this.values()[field.key] ?? '';
    if (field.type === 'toggle' && value !== '') {
      return value === 'on' ? 'On' : 'Off';
    }
    return value;
  }
}
