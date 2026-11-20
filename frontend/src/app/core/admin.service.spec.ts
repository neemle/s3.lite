import { describe, expect, it } from 'vitest';
import { formatBytes, formatCount, formatDate, percent } from './format';
import { parseConfig } from './admin.service';

describe('parseConfig', () => {
  it('reads the keys of a line and where it points', () => {
    const [line] = parseConfig('api requests_max=100 cors_allow_origin=* list_quorum=strict');
    expect([line.subsystem, line.target, line.commented]).toEqual(['api', '', false]);
    expect(line.pairs).toEqual([
      { key: 'requests_max', value: '100' },
      { key: 'cors_allow_origin', value: '*' },
      { key: 'list_quorum', value: 'strict' },
    ]);
    expect(line.text).toBe('api requests_max=100 cors_allow_origin=* list_quorum=strict');
  });

  it('reads a subsystem with a target, quoted values and empty values', () => {
    const lines = parseConfig('notify_webhook:primary endpoint="http://host/a b" enable=on\nsite name= region=');
    expect(lines[0].subsystem).toBe('notify_webhook');
    expect(lines[0].target).toBe('primary');
    expect(lines[0].pairs).toEqual([
      { key: 'endpoint', value: 'http://host/a b' },
      { key: 'enable', value: 'on' },
    ]);
    expect(lines[1].pairs).toEqual([
      { key: 'name', value: '' },
      { key: 'region', value: '' },
    ]);
  });

  it('marks a commented line, skips blank lines and reads a line with no keys', () => {
    const lines = parseConfig('\n# compression enable=off\n\nscanner\n');
    expect(lines.map((line) => [line.subsystem, line.commented, line.pairs.length])).toEqual([
      ['compression', true, 1],
      ['scanner', false, 0],
    ]);
    expect(lines[0].text).toBe('compression enable=off');
  });
});

describe('format', () => {
  it('writes a size in the unit that fits', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(1023)).toBe('1023 B');
    expect(formatBytes(1536)).toBe('1.5 KiB');
    expect(formatBytes(150 * 1024 * 1024)).toBe('150 MiB');
    expect(formatBytes(5 * 1024 ** 5 * 1024)).toBe('5120 PiB');
    expect(formatBytes(-2048)).toBe('-2.0 KiB');
    expect(formatBytes(null)).toBe('–');
    expect(formatBytes(undefined)).toBe('–');
    expect(formatBytes(Number.NaN)).toBe('–');
  });

  it('writes a time, and nothing for no time or the zero time of the server', () => {
    expect(formatDate(null)).toBe('–');
    expect(formatDate('')).toBe('–');
    expect(formatDate('0001-01-01T00:00:00Z')).toBe('–');
    expect(formatDate('garbage')).toBe('–');
    expect(formatDate(new Date('2024-05-06T07:08:09Z'))).toMatch(/2024/);
    expect(formatDate('2024-05-06T07:08:09Z')).toMatch(/2024/);
  });

  it('writes a count and a share', () => {
    expect(formatCount(null)).toBe('–');
    expect(formatCount(1234)).toBe((1234).toLocaleString());
    expect(percent(1, 4)).toBe(25);
    expect(percent(5, 4)).toBe(100);
    expect(percent(-1, 4)).toBe(0);
    expect(percent(1, 0)).toBe(0);
  });
});
