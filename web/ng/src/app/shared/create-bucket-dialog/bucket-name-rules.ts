import { AbstractControl, ValidationErrors, ValidatorFn } from '@angular/forms';

export interface NameRule {
  readonly id: string;
  readonly label: string;
  readonly passes: (name: string) => boolean;
}

const IPV4 = /^\d{1,3}(\.\d{1,3}){3}$/;

/** S3 bucket naming rules (the React console's BucketNamingRules checklist). */
export const NAME_RULES: readonly NameRule[] = [
  {
    id: 'length',
    label: 'Between 3 and 63 characters long',
    passes: (n) => n.length >= 3 && n.length <= 63,
  },
  {
    id: 'charset',
    label: 'Only lowercase letters, numbers, dots and hyphens',
    passes: (n) => /^[a-z0-9.-]*$/.test(n),
  },
  {
    id: 'edges',
    label: 'Starts and ends with a letter or number',
    passes: (n) => /^[a-z0-9]/.test(n) && /[a-z0-9]$/.test(n),
  },
  {
    id: 'dots',
    label: 'No two adjacent dots, no dot next to a hyphen',
    passes: (n) => !/\.\.|\.-|-\./.test(n),
  },
  {
    id: 'ip',
    label: 'Not formatted as an IP address',
    passes: (n) => !IPV4.test(n),
  },
];

/** Rules the name breaks (empty name breaks none, `required` covers it). */
export function brokenRules(name: string): NameRule[] {
  return name === '' ? [] : NAME_RULES.filter((rule) => !rule.passes(name));
}

export function bucketNameValidator(
  taken: () => readonly string[],
): ValidatorFn {
  return (control: AbstractControl<string>): ValidationErrors | null => {
    const value = control.value ?? '';
    if (brokenRules(value).length > 0) {
      return { naming: true };
    }
    return taken().includes(value) ? { taken: true } : null;
  };
}
