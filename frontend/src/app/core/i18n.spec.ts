import { TestBed } from '@angular/core/testing';
import { EN } from '../i18n/en';
import { UK } from '../i18n/uk';
import { I18n, detectLanguage, fill } from './i18n';

describe('dictionaries', () => {
  it('have the same keys in every language', () => {
    expect(Object.keys(UK).sort()).toEqual(Object.keys(EN).sort());
  });

  it('keep the marks of a text in its translation', () => {
    const marks = (message: unknown) => JSON.stringify(message).match(/\{\w+\}/g)?.sort().join(',') ?? '';
    const uk = UK as Record<string, unknown>;
    for (const [key, message] of Object.entries(EN)) {
      const english = new Set(marks(message).split(',').filter(Boolean));
      const ukrainian = new Set(marks(uk[key]).split(',').filter(Boolean));
      // A plural form may leave out the count when the word itself carries it ("one file"), never add a mark.
      for (const mark of ukrainian) {
        expect(english.has(mark), `${key}: ${mark}`).toBe(true);
      }
    }
  });
});

describe('detectLanguage', () => {
  it('picks the first language the console has', () => {
    expect(detectLanguage(['de-DE', 'uk-UA', 'en'])).toBe('uk');
    expect(detectLanguage(['en-GB'])).toBe('en');
  });

  it('falls back to English', () => {
    expect(detectLanguage(['fr'])).toBe('en');
    expect(detectLanguage([])).toBe('en');
  });
});

describe('fill', () => {
  it('replaces the marks that have a value and keeps the others', () => {
    expect(fill('{a} and {b}', { a: 1 })).toBe('1 and {b}');
    expect(fill('plain')).toBe('plain');
  });
});

describe('I18n', () => {
  function service(language: 'en' | 'uk'): I18n {
    TestBed.configureTestingModule({});
    const i18n = TestBed.inject(I18n);
    i18n.prefer(language);
    return i18n;
  }

  afterEach(() => localStorage.clear());

  it('picks the plural form of the language', () => {
    const english = service('en');
    expect(english.t('files.objects', { count: 1 })).toBe('1 file');
    expect(english.t('files.objects', { count: 2 })).toBe('2 files');
    english.prefer('uk');
    const forms = [1, 2, 5, 21].map((count) => english.t('files.objects', { count }));
    expect(new Set(forms.map((text) => text.replace(/^\d+ /, ''))).size).toBeGreaterThanOrEqual(3);
  });

  it('formats sizes in binary units', () => {
    const i18n = service('en');
    expect(i18n.bytes(0)).toBe('0 B');
    expect(i18n.bytes(1536)).toBe('1.5 KiB');
    expect(i18n.bytes(null)).toBe('–');
  });

  it('shows a missing date as a dash', () => {
    const i18n = service('en');
    expect(i18n.date(null)).toBe('–');
    expect(i18n.date('0001-01-01T00:00:00Z')).toBe('–');
  });

  it('remembers the language the user chose', () => {
    service('uk');
    expect(localStorage.getItem('s3lite-console-language')).toBe('uk');
  });
});
