import { I18n, MessageKey } from '../core/i18n';
import { Choice } from '../shared/pick-list';

/** The permission sets every storage comes with, in the order an administrator looks for them. */
export const BUILTIN_POLICIES = ['readwrite', 'readonly', 'writeonly', 'diagnostics', 'consoleAdmin', 'consolereadonly', 'iamAdmin', 'infraAdmin', 'tablesReadWrite', 'tablesReadOnly', 'tablesAdmin'];

/** The name of a permission set in words; the name itself for one that an administrator made. */
export function policyLabel(i18n: I18n, name: string): string {
  return BUILTIN_POLICIES.includes(name) ? i18n.t(`policy.${name}` as MessageKey) : name;
}

export function policyDescription(i18n: I18n, name: string): string {
  return i18n.t(BUILTIN_POLICIES.includes(name) ? (`policy.${name}.desc` as MessageKey) : 'policy.custom.desc');
}

/** The permission sets as choices to tick: the ones that come with the storage first, then the rest by name. */
export function policyChoices(i18n: I18n, names: string[]): Choice[] {
  const rank = (name: string) => (BUILTIN_POLICIES.includes(name) ? BUILTIN_POLICIES.indexOf(name) : BUILTIN_POLICIES.length);
  return [...names]
    .sort((a, b) => rank(a) - rank(b) || a.localeCompare(b))
    .map((name) => ({ value: name, label: policyLabel(i18n, name), description: policyDescription(i18n, name) }));
}

/** The names in a list the server keeps as a text with commas. */
export function splitNames(text: string | undefined): string[] {
  return (text ?? '').split(',').map((name) => name.trim()).filter(Boolean);
}
