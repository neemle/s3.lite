import { Injectable, Pipe, PipeTransform, computed, effect, inject, signal } from '@angular/core';
import { EN } from '../i18n/en';
import { UK } from '../i18n/uk';

export type Lang = 'en' | 'uk';
export type LangPreference = 'auto' | Lang;

/** A message is a text, or the forms of a text for a count (Ukrainian has four forms, English two). */
export type Message = string | { one?: string; few?: string; many?: string; other: string };

export type MessageKey = keyof typeof EN;
export type Params = Record<string, string | number>;

export const LANGUAGES: { code: Lang; name: string }[] = [
  { code: 'en', name: 'English' },
  { code: 'uk', name: 'Українська' },
];

const DICTIONARIES: Record<Lang, Record<string, Message>> = { en: EN, uk: UK };
const KEY = 's3lite-console-language';

function stored(): LangPreference {
  try {
    const value = localStorage.getItem(KEY);
    return value === 'en' || value === 'uk' ? value : 'auto';
  } catch {
    return 'auto';
  }
}

/** The language of the browser, when the console has it; English otherwise. */
export function detectLanguage(languages: readonly string[] = typeof navigator === 'undefined' ? [] : navigator.languages): Lang {
  for (const language of languages) {
    const code = language.toLowerCase().split('-')[0];
    if (code === 'uk' || code === 'en') {
      return code;
    }
  }
  return 'en';
}

/** Fills the `{name}` marks of a text. */
export function fill(text: string, params?: Params): string {
  return params ? text.replace(/\{(\w+)\}/g, (mark, name: string) => (name in params ? String(params[name]) : mark)) : text;
}

/** The translations and the formats of numbers, sizes and dates for the language the user chose. */
@Injectable({ providedIn: 'root' })
export class I18n {
  readonly preference = signal<LangPreference>(stored());
  readonly lang = computed<Lang>(() => {
    const preference = this.preference();
    return preference === 'auto' ? detectLanguage() : preference;
  });

  constructor() {
    effect(() => {
      if (typeof document !== 'undefined') {
        document.documentElement.lang = this.lang();
      }
    });
  }

  prefer(preference: LangPreference): void {
    this.preference.set(preference);
    try {
      if (preference === 'auto') {
        localStorage.removeItem(KEY);
      } else {
        localStorage.setItem(KEY, preference);
      }
    } catch {
      // The choice then lasts until the page is reloaded.
    }
  }

  /** The text for a key that may not exist (the keys of a setting are made from its name); null when there is none. */
  maybe(key: string, params?: Params): string | null {
    return key in DICTIONARIES.en ? this.t(key as MessageKey, params) : null;
  }

  /** The text for a key; a count in the parameters picks the form of the text. */
  t(key: MessageKey, params?: Params): string {
    const lang = this.lang();
    const message = DICTIONARIES[lang][key] ?? DICTIONARIES.en[key] ?? key;
    if (typeof message === 'string') {
      return fill(message, params);
    }
    const count = Number(params?.['count'] ?? 0);
    const form = new Intl.PluralRules(lang).select(count);
    const forms: Record<string, string | undefined> = message;
    return fill(forms[form] ?? message.other, params);
  }

  number(value: number, options?: Intl.NumberFormatOptions): string {
    return new Intl.NumberFormat(this.lang(), options).format(value);
  }

  /** A size in bytes in binary units: 1.5 MiB. */
  bytes(value: number | null | undefined): string {
    if (value === null || value === undefined || Number.isNaN(value)) {
      return '–';
    }
    const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'].map((unit) => this.t(`unit.${unit}` as MessageKey));
    let size = Math.abs(value);
    let unit = 0;
    while (size >= 1024 && unit < units.length - 1) {
      size /= 1024;
      unit++;
    }
    const digits = unit === 0 || size >= 100 ? 0 : size >= 10 ? 1 : 2;
    return `${value < 0 ? '-' : ''}${this.number(size, { maximumFractionDigits: digits })} ${units[unit]}`;
  }

  date(value: Date | string | null | undefined, style: 'short' | 'long' = 'short'): string {
    if (!value) {
      return '–';
    }
    const date = value instanceof Date ? value : new Date(value);
    if (Number.isNaN(date.getTime()) || date.getUTCFullYear() <= 1) {
      return '–';
    }
    return new Intl.DateTimeFormat(this.lang(), style === 'long' ? { dateStyle: 'long', timeStyle: 'short' } : { dateStyle: 'medium', timeStyle: 'short' }).format(date);
  }

  /** A length of time in the two biggest units that matter: "2 days 3 hours", "5 minutes". */
  duration(totalSeconds: number): string {
    const seconds = Math.max(0, Math.floor(totalSeconds));
    const parts: [MessageKey, number][] = [['duration.days', Math.floor(seconds / 86400)], ['duration.hours', Math.floor((seconds % 86400) / 3600)], ['duration.minutes', Math.floor((seconds % 3600) / 60)], ['duration.seconds', seconds % 60]];
    const first = parts.findIndex(([, count]) => count > 0);
    const shown = first < 0 ? [parts[3]] : parts.slice(first, first + 2).filter(([, count]) => count > 0);
    return shown.map(([key, count]) => this.t(key, { count })).join(' ');
  }

  /** "3 hours ago": how long ago a time was, for a list; the full time goes in the tooltip. */
  ago(value: Date | string | null | undefined, now = Date.now()): string {
    const date = value instanceof Date ? value : value ? new Date(value) : null;
    if (!date || Number.isNaN(date.getTime()) || date.getUTCFullYear() <= 1) {
      return '–';
    }
    const seconds = Math.round((date.getTime() - now) / 1000);
    const steps: [Intl.RelativeTimeFormatUnit, number][] = [['year', 31536000], ['month', 2592000], ['day', 86400], ['hour', 3600], ['minute', 60]];
    const format = new Intl.RelativeTimeFormat(this.lang(), { numeric: 'auto' });
    for (const [unit, size] of steps) {
      if (Math.abs(seconds) >= size) {
        return format.format(Math.round(seconds / size), unit);
      }
    }
    return format.format(Math.round(seconds), 'second');
  }
}

/** `{{ 'key' | t }}` or `{{ 'key' | t: { count: 3 } }}`; it follows the language the user picks. */
@Pipe({ name: 't', pure: false })
export class TranslatePipe implements PipeTransform {
  private readonly i18n = inject(I18n);

  transform(key: MessageKey, params?: Params): string {
    return this.i18n.t(key, params);
  }
}
