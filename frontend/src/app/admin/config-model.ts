import { ConfigLine } from '../core/admin.service';

/** What the server says about one setting of a subsystem. */
export interface KeyHelp {
  key: string;
  type: string;
  description: string;
  optional: boolean;
  multipleTargets?: boolean;
}

/** What the server says about a subsystem and its settings. */
export interface SubsystemHelp {
  subSys: string;
  description: string;
  multipleTargets: boolean;
  keysHelp: KeyHelp[];
}

/** The control a setting is changed with, picked from its type. */
export type Control =
  | { kind: 'switch'; on: string; off: string }
  | { kind: 'number' }
  | { kind: 'choice'; options: string[] }
  | { kind: 'text'; secret: boolean };

/** The groups the settings are sorted into, with the subsystems of each in the order they are shown. */
export const SETTING_GROUPS: { id: 'general' | 'performance' | 'storage' | 'signin' | 'notify' | 'logging' | 'other'; subsystems: string[] }[] = [
  { id: 'general', subsystems: ['site'] },
  { id: 'performance', subsystems: ['api', 'scanner', 'heal', 'ilm', 'batch', 'drive'] },
  { id: 'storage', subsystems: ['storage_class', 'compression'] },
  { id: 'signin', subsystems: ['identity_openid', 'identity_ldap', 'identity_tls', 'identity_plugin', 'policy_plugin'] },
  { id: 'notify', subsystems: ['notify_webhook', 'notify_amqp', 'notify_kafka', 'notify_mqtt', 'notify_nats', 'notify_nsq', 'notify_mysql', 'notify_postgres', 'notify_elasticsearch', 'notify_redis'] },
  { id: 'logging', subsystems: ['logger_webhook', 'audit_webhook', 'audit_kafka'] },
  { id: 'other', subsystems: ['etcd'] },
];

/** The group a subsystem is in; the last one for a subsystem the console does not know. */
export function groupOf(subsystem: string): (typeof SETTING_GROUPS)[number]['id'] {
  return SETTING_GROUPS.find((group) => group.subsystems.includes(subsystem))?.id ?? 'other';
}

/** The values a setting can take, when its description lists them: `(default|slow|fast)`. */
export function optionsOf(help: KeyHelp): string[] | null {
  const match = /\(([A-Za-z0-9_.-]+(?:\|[A-Za-z0-9_.-]+)+)\)/.exec(help.description ?? '');
  if (match) {
    return match[1].split('|');
  }
  if (help.type.includes('|') && help.type !== 'on|off') {
    return help.type.split('|').map((option) => option.replace(/\*$/, ''));
  }
  return null;
}

export function controlFor(help: KeyHelp): Control {
  if (help.type === 'on|off') {
    return { kind: 'switch', on: 'on', off: 'off' };
  }
  if (help.type === 'bool' || help.type === 'boolean') {
    return { kind: 'switch', on: 'true', off: 'false' };
  }
  const options = optionsOf(help);
  if (options) {
    return { kind: 'choice', options };
  }
  if (help.type === 'number' || help.type === 'int') {
    return { kind: 'number' };
  }
  return { kind: 'text', secret: /(password|secret|token|credentials|dsn|connection_string)/i.test(help.key) };
}

/** The value a setting has when nobody has set it, as far as the server says. */
export function defaultOf(help: KeyHelp): string | undefined {
  const described = /\(default: '([^']*)'\)/.exec(help.description ?? '');
  if (described) {
    return described[1];
  }
  const starred = help.type.split('|').find((option) => option.endsWith('*'));
  return starred?.replace(/\*$/, '');
}

/** The description of a setting without the note about its default, which the form shows by itself. */
export function plainDescription(help: KeyHelp): string {
  return (help.description ?? '').replace(/\s*\(default: '[^']*'\)\s*/, ' ').trim();
}

/** "requests_max" as a label when nothing better is known: "Requests max". */
export function prettyKey(key: string): string {
  const words = key.replace(/_/g, ' ');
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** A value as it goes into a line of the configuration: quoted when it holds a space or a quote. */
export function quoteValue(value: string): string {
  return /[\s"]/.test(value) ? `"${value.replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"` : value;
}

/** `subsystem[:target] key=value ...` for the keys that changed. */
export function buildLine(subsystem: string, target: string, changes: { key: string; value: string }[]): string {
  const name = target ? `${subsystem}:${target}` : subsystem;
  return [name, ...changes.map((change) => `${change.key}=${quoteValue(change.value)}`)].join(' ');
}

/** The current values of one subsystem (or one target of it) from the lines the server prints. */
export function valuesOf(lines: ConfigLine[], subsystem: string, target: string): Record<string, string> {
  const line = lines.find((candidate) => candidate.subsystem === subsystem && candidate.target === target);
  return Object.fromEntries((line?.pairs ?? []).map((pair) => [pair.key, pair.value]));
}

/** The targets a subsystem has, such as the `primary` of `notify_webhook:primary`. */
export function targetsOf(lines: ConfigLine[], subsystem: string): ConfigLine[] {
  return lines.filter((line) => line.subsystem === subsystem && line.target !== '');
}

/** The rule for the name of a target: letters, digits, _ and -. */
export function targetNameProblem(name: string): boolean {
  return !/^[A-Za-z0-9_-]{1,64}$/.test(name);
}

/** Whether a switch value reads as on. */
export function isOn(value: string | undefined, control: { on: string }): boolean {
  return (value ?? '').toLowerCase() === control.on || (control.on === 'true' && value === 'on');
}
