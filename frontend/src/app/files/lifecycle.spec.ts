import { describe, expect, it } from 'vitest';
import { SimpleRule, accessOf, buildLifecycle, folderPrefix, freshRuleId, parseLifecycle, publicReadPolicy, ruleProblem } from './lifecycle';

const simple = (extra: Partial<SimpleRule> = {}): SimpleRule => ({ kind: 'simple', id: 'r1', enabled: true, prefix: 'logs/', action: 'expire', days: 30, tier: '', ...extra });

const wrap = (rules: string) => `<LifecycleConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/">${rules}</LifecycleConfiguration>`;

describe('parseLifecycle', () => {
  it('reads an expiry rule with a folder', () => {
    const rules = parseLifecycle(wrap('<Rule><ID>old-logs</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule>'));
    expect(rules).toEqual([{ kind: 'simple', id: 'old-logs', enabled: true, prefix: 'logs/', action: 'expire', days: 30, tier: '' }]);
  });

  it('reads the old way of writing the prefix, a disabled rule and a transition', () => {
    const rules = parseLifecycle(wrap('<Rule><ID>t</ID><Status>Disabled</Status><Prefix></Prefix><Transition><Days>90</Days><StorageClass>COLD</StorageClass></Transition></Rule>'));
    expect(rules).toEqual([{ kind: 'simple', id: 't', enabled: false, prefix: '', action: 'transition', days: 90, tier: 'COLD' }]);
  });

  it('reads the rules for old versions and for unfinished uploads', () => {
    const rules = parseLifecycle(wrap('<Rule><ID>a</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><NoncurrentVersionExpiration><NoncurrentDays>7</NoncurrentDays></NoncurrentVersionExpiration></Rule><Rule><ID>b</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><AbortIncompleteMultipartUpload><DaysAfterInitiation>2</DaysAfterInitiation></AbortIncompleteMultipartUpload></Rule>'));
    expect(rules.map((rule) => rule.kind === 'simple' && [rule.action, rule.days])).toEqual([['noncurrent', 7], ['abort', 2]]);
  });

  it('keeps what the form cannot show as a custom rule', () => {
    const filtered = '<Rule><ID>x</ID><Status>Enabled</Status><Filter><And><Prefix>a/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And></Filter><Expiration><Days>5</Days></Expiration></Rule>';
    const several = '<Rule><ID>y</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>5</Days></Expiration><NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule>';
    const dated = '<Rule><ID>z</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Date>2030-01-01T00:00:00Z</Date></Expiration></Rule>';
    const rules = parseLifecycle(wrap(filtered + several + dated));
    expect(rules.map((rule) => rule.kind)).toEqual(['custom', 'custom', 'custom']);
    expect(rules.map((rule) => rule.id)).toEqual(['x', 'y', 'z']);
  });

  it('finds no rules in an answer without any', () => {
    expect(parseLifecycle('')).toEqual([]);
    expect(parseLifecycle(wrap(''))).toEqual([]);
  });
});

describe('buildLifecycle', () => {
  it('writes the rules of the form and reads them back unchanged', () => {
    const rules = [simple(), simple({ id: 'r2', action: 'transition', days: 60, tier: 'COLD', prefix: '' }), simple({ id: 'r3', action: 'noncurrent', days: 7, enabled: false }), simple({ id: 'r4', action: 'abort', days: 1 })];
    expect(parseLifecycle(buildLifecycle(rules))).toEqual(rules);
  });

  it('escapes what is typed', () => {
    const xml = buildLifecycle([simple({ id: 'a<b', prefix: 'x&y/' })]);
    expect(xml).toContain('a&lt;b');
    expect(parseLifecycle(xml)[0]).toMatchObject({ id: 'a<b', prefix: 'x&y/' });
  });

  it('writes a custom rule back as it was, with the status it has now', () => {
    const custom = '<Rule><ID>x</ID><Status>Enabled</Status><Filter><And><Prefix>a/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And></Filter><Expiration><Days>5</Days></Expiration></Rule>';
    const [rule] = parseLifecycle(wrap(custom));
    const off = buildLifecycle([{ ...rule, enabled: false }]);
    expect(off).toContain('<Status>Disabled</Status>');
    expect(off).toContain('<Tag>');
    expect(parseLifecycle(off)[0]).toMatchObject({ kind: 'custom', enabled: false });
  });
});

describe('helpers', () => {
  it('names a new rule so that no other rule has the name', () => {
    expect(freshRuleId([])).toBe('rule-1');
    expect(freshRuleId([simple({ id: 'rule-1' }), simple({ id: 'rule-2' })])).toBe('rule-3');
  });

  it('wants days, and a tier for a transition', () => {
    expect(ruleProblem(simple())).toBeNull();
    expect(ruleProblem(simple({ days: 0 }))).toBe('days');
    expect(ruleProblem(simple({ days: 1.5 }))).toBe('days');
    expect(ruleProblem(simple({ action: 'transition', tier: '' }))).toBe('tier');
    expect(ruleProblem(simple({ action: 'transition', tier: 'COLD' }))).toBeNull();
  });

  it('writes a folder as the prefix of a rule', () => {
    expect(folderPrefix(' /logs/2024/ ')).toBe('logs/2024/');
    expect(folderPrefix('')).toBe('');
    expect(folderPrefix('/')).toBe('');
  });
});

describe('accessOf', () => {
  it('says private when there is no policy', () => {
    expect(accessOf('b', null)).toBe('private');
    expect(accessOf('b', '')).toBe('private');
    expect(accessOf('b', '{"Statement":[]}')).toBe('private');
  });

  it('recognizes the public read that the console writes, however the server spells it', () => {
    expect(accessOf('b', publicReadPolicy('b'))).toBe('public');
    expect(accessOf('b', '{"Version":"2012-10-17","Statement":[{"Sid":"x","Effect":"Allow","Principal":"*","Action":"s3:GetObject","Resource":"arn:aws:s3:::b/*"}]}')).toBe('public');
  });

  it('calls anything else custom', () => {
    expect(accessOf('b', publicReadPolicy('other'))).toBe('custom');
    expect(accessOf('b', '{"Statement":[{"Effect":"Deny","Principal":"*","Action":"s3:*","Resource":"*"}]}')).toBe('custom');
    expect(accessOf('b', 'not json')).toBe('custom');
  });
});
