import { FormControl, FormRecord, Validators } from '@angular/forms';
import { IdpField, IdpValues } from './idp-fields';

export type IdpForm = FormRecord<FormControl<string>>;

/**
 * One string control per field. Toggles hold `on` / `off`, or '' while untouched so that
 * a create request only carries the toggles the user actually set.
 */
export function buildIdpForm(
  fields: readonly IdpField[],
  values: IdpValues = {},
): IdpForm {
  const controls: Record<string, FormControl<string>> = {};
  for (const item of fields) {
    controls[item.key] = new FormControl(values[item.key] ?? '', {
      nonNullable: true,
      validators: item.required ? [Validators.required] : [],
    });
  }
  return new FormRecord(controls);
}

/**
 * Space separated `key=value` pairs as the `input` of the IDP endpoints. A key is sent when it
 * has a value or when it had one before (an emptied field clears the key).
 */
export function buildInput(
  fields: readonly IdpField[],
  values: IdpValues,
  original: IdpValues = {},
): string {
  return fields
    .filter(
      (item) =>
        (values[item.key] ?? '') !== '' || (original[item.key] ?? '') !== '',
    )
    .map((item) => `${item.key}=${values[item.key] ?? ''}`)
    .join(' ');
}
