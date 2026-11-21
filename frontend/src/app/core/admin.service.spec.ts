import { describe, expect, it } from 'vitest';
import { parseConfig, tierConfig } from './admin.service';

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

describe('tierConfig', () => {
  const form = { kind: 's3' as const, name: ' COLD ', endpoint: ' https://remote ', accessKey: ' AK ', secretKey: 'SK', accountName: '', accountKey: '', credentials: '', bucket: ' archive ', prefix: '', region: 'eu', storageClass: '' };

  it('describes an S3 tier and leaves out what the form leaves empty', () => {
    expect(tierConfig(form)).toEqual({ Version: 'v1', Type: 's3', Name: 'COLD', S3: { Name: 'COLD', Endpoint: 'https://remote', Bucket: 'archive', Region: 'eu', AccessKey: 'AK', SecretKey: 'SK' } });
  });

  it('describes an Azure tier by its account', () => {
    const config = tierConfig({ ...form, kind: 'azure', accountName: 'acct', accountKey: 'key', accessKey: 'ignored' });
    expect(config.Type).toBe('azure');
    expect(config.Azure).toEqual({ Name: 'COLD', Endpoint: 'https://remote', Bucket: 'archive', Region: 'eu', AccountName: 'acct', AccountKey: 'key' });
    expect(config.S3).toBeUndefined();
  });

  it('sends the credentials file of a Google tier as base64 of its text, whatever the characters', () => {
    const config = tierConfig({ ...form, kind: 'gcs', credentials: '{"k":"é"}' });
    expect(config.GCS?.Creds).toBe(btoa(String.fromCharCode(...new TextEncoder().encode('{"k":"é"}'))));
    expect(tierConfig({ ...form, kind: 'gcs', credentials: '  ' }).GCS?.Creds).toBeUndefined();
  });
});
