// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import policyCustom from '../fixtures/bucket/policy-custom.json';
import policyMcPrefix from '../fixtures/bucket/policy-mc-prefix.json';
import policyPublic from '../fixtures/bucket/policy-public.json';
import policyRules from '../fixtures/bucket/policy-rules.json';
import { PolicyRules } from './policy-rules';

const ARN = 'arn:aws:s3:::data';
const ANONYMOUS = { Effect: 'Allow', Principal: { AWS: ['*'] } };
const COMMON = { ...ANONYMOUS, Action: ['s3:GetBucketLocation'], Resource: [ARN] };
const LIST = { ...ANONYMOUS, Action: ['s3:ListBucket'], Resource: [ARN] };
const LIST_MULTIPART = { ...ANONYMOUS, Action: ['s3:ListBucketMultipartUploads'], Resource: [ARN] };
const READ = (resource: string) => ({ ...ANONYMOUS, Action: ['s3:GetObject'], Resource: [resource] });
const WRITE_ACTIONS = ['s3:AbortMultipartUpload', 's3:DeleteObject', 's3:ListMultipartUploadParts', 's3:PutObject'];
const WRITE = (resource: string) => ({ ...ANONYMOUS, Action: WRITE_ACTIONS, Resource: [resource] });

function document(...statements: unknown[]): string {
  return JSON.stringify({ Version: '2012-10-17', Statement: statements });
}

function rulesOf(...statements: unknown[]) {
  return PolicyRules.parse('data', document(...statements));
}

/** The recorded answers of the server carry their policy text as the body. */
function recorded(fixture: { body: string }): PolicyRules {
  return PolicyRules.parse('fx-admin', fixture.body);
}

describe('PolicyRules read from what the server stored (recorded)', () => {
  it('knows a bucket whose whole content is readable as public', () => {
    const rules = recorded(policyPublic);
    expect(rules.rules()).toEqual([{ prefix: '', access: 'readonly' }]);
    expect(rules.kind()).toBe('PUBLIC');
  });

  it('reads the rules per prefix that the console writes', () => {
    const rules = recorded(policyRules);
    expect(rules.rules()).toEqual([
      { prefix: 'pub/', access: 'readonly' },
      { prefix: 'up/', access: 'writeonly' },
    ]);
    expect(rules.kind()).toBe('CUSTOM');
  });

  it('reads the rule that mc anonymous writes for a prefix (listing allowed for exactly that prefix)', () => {
    expect(recorded(policyMcPrefix).rules()).toEqual([{ prefix: 'docs', access: 'readonly' }]);
  });

  it('leaves a hand written policy alone: no rules, custom, and the same statements come back', () => {
    const rules = recorded(policyCustom);
    expect(rules.rules()).toEqual([]);
    expect(rules.kind()).toBe('CUSTOM');
    expect(JSON.parse(rules.toJson() as string).Statement).toEqual(JSON.parse(policyCustom.body).Statement);
  });

  it('writes a policy that reads back as the same rules', () => {
    for (const fixture of [policyPublic, policyRules, policyMcPrefix]) {
      const rules = recorded(fixture);
      expect(PolicyRules.parse('fx-admin', rules.toJson()).rules()).toEqual(rules.rules());
    }
  });
});

describe('PolicyRules', () => {
  it('is private without a policy, and for a policy without statements', () => {
    expect(PolicyRules.none('data').kind()).toBe('PRIVATE');
    expect(PolicyRules.parse('data', null).kind()).toBe('PRIVATE');
    expect(PolicyRules.parse('data', '{"Version":"2012-10-17"}').kind()).toBe('PRIVATE');
    expect(PolicyRules.none('data').toJson()).toBeNull();
    expect(PolicyRules.none('data').rules()).toEqual([]);
  });

  it('refuses text that is not JSON', () => {
    expect(() => PolicyRules.parse('data', 'not json')).toThrow('not valid JSON');
    expect(() => PolicyRules.parse('data', '')).toThrow(expect.objectContaining({ status: 400 }));
  });

  it('writes the public policy as bucket statements and one object statement', () => {
    expect(JSON.parse(PolicyRules.none('data').with('', 'readonly').toJson() as string)).toEqual({
      Version: '2012-10-17',
      Statement: [COMMON, LIST, READ(`${ARN}/*`)],
    });
  });

  it('lets readers list below their prefixes and writers list uploads', () => {
    const rules = PolicyRules.none('data').with('photos/', 'readonly').with('inbox/', 'writeonly').with('shared/', 'readwrite');
    expect(JSON.parse(rules.toJson() as string).Statement).toEqual([
      COMMON,
      LIST_MULTIPART,
      { ...LIST, Condition: { StringLike: { 's3:prefix': ['photos/*', 'shared/*'] } } },
      WRITE(`${ARN}/inbox/*`),
      READ(`${ARN}/photos/*`),
      { ...ANONYMOUS, Action: ['s3:GetObject', ...WRITE_ACTIONS], Resource: [`${ARN}/shared/*`] },
    ]);
    expect(rules.rules().map((rule) => rule.prefix)).toEqual(['inbox/', 'photos/', 'shared/']);
  });

  it('lists everything for a reader of the whole bucket, and nothing for a writer alone', () => {
    const reader = PolicyRules.none('data').with('photos/', 'readonly').with('', 'readonly');
    expect(JSON.parse(reader.toJson() as string).Statement).toContainEqual(LIST);
    const writer = PolicyRules.none('data').with('inbox/', 'writeonly');
    expect(JSON.parse(writer.toJson() as string).Statement).toEqual([COMMON, LIST_MULTIPART, WRITE(`${ARN}/inbox/*`)]);
  });

  it('changes the access of a prefix and takes a rule away without touching the others', () => {
    const rules = PolicyRules.none('data').with('a/', 'readonly').with('b/', 'readonly');
    expect(rules.with('a/', 'readwrite').rules()).toEqual([
      { prefix: 'a/', access: 'readwrite' },
      { prefix: 'b/', access: 'readonly' },
    ]);
    expect(rules.without('a/').rules()).toEqual([{ prefix: 'b/', access: 'readonly' }]);
    expect(rules.without('missing/').rules()).toHaveLength(2);
    expect(rules.without('a/').without('b/').toJson()).toBeNull();
    // The first object is not changed by the later ones.
    expect(rules.rules()).toHaveLength(2);
  });

  it('calls a policy public only when the whole bucket is readable and nothing else is in it', () => {
    const publicRead = PolicyRules.none('data').with('', 'readonly');
    expect(publicRead.kind()).toBe('PUBLIC');
    expect(publicRead.with('', 'readwrite').kind()).toBe('CUSTOM');
    expect(publicRead.with('x/', 'readonly').kind()).toBe('CUSTOM');
    expect(rulesOf(COMMON, LIST, READ(`${ARN}/*`), { Effect: 'Deny', Principal: '*', Action: 's3:DeleteObject', Resource: `${ARN}/*` }).kind()).toBe('CUSTOM');
  });
});

describe('PolicyRules sorting the statements of a policy', () => {
  it('needs the bucket statements around a grant: a grant alone is not a rule', () => {
    expect(rulesOf(READ(`${ARN}/*`)).rules()).toEqual([]);
    expect(rulesOf(COMMON, READ(`${ARN}/*`)).rules()).toEqual([]);
    expect(rulesOf(LIST, READ(`${ARN}/*`)).rules()).toEqual([]);
    expect(rulesOf(COMMON, WRITE(`${ARN}/*`)).rules()).toEqual([]);
    expect(rulesOf(COMMON, LIST_MULTIPART, WRITE(`${ARN}/*`)).rules()).toEqual([{ prefix: '', access: 'writeonly' }]);
  });

  it('keeps the statements of a grant that is not a rule, and the rules next to them', () => {
    const lonely = READ(`${ARN}/lonely/*`);
    const rules = rulesOf(COMMON, { ...LIST, Condition: { StringLike: { 's3:prefix': ['open/*'] } } }, READ(`${ARN}/open/*`), lonely);
    expect(rules.rules()).toEqual([{ prefix: 'open/', access: 'readonly' }]);
    expect(JSON.parse(rules.toJson() as string).Statement).toContainEqual(lonely);
  });

  it('merges a reader and a writer of one prefix into read and write', () => {
    expect(rulesOf(COMMON, LIST, LIST_MULTIPART, READ(`${ARN}/*`), WRITE(`${ARN}/*`)).rules()).toEqual([{ prefix: '', access: 'readwrite' }]);
    expect(rulesOf(COMMON, LIST, LIST_MULTIPART, { ...ANONYMOUS, Action: ['s3:GetObject', ...WRITE_ACTIONS], Resource: [`${ARN}/*`] }).rules()).toEqual([{ prefix: '', access: 'readwrite' }]);
  });

  it('accepts one statement for several prefixes, one object instead of a list, and a Sid', () => {
    const rules = rulesOf({ ...COMMON, Sid: 'one' }, LIST, { ...READ(''), Resource: [`${ARN}/a/*`, `${ARN}/b/*`] });
    expect(rules.rules().map((rule) => rule.prefix)).toEqual(['a/', 'b/']);
    expect(PolicyRules.parse('data', JSON.stringify({ Statement: READ(`${ARN}/*`) })).rules()).toEqual([]);
  });

  it('accepts a principal written as a plain star, and refuses other principals, denials and extra keys', () => {
    const star = { Effect: 'Allow', Principal: '*' };
    expect(rulesOf({ ...star, Action: 's3:GetBucketLocation', Resource: ARN }, { ...star, Action: 's3:ListBucket', Resource: ARN }, { ...star, Action: 's3:GetObject', Resource: `${ARN}/*` }).kind()).toBe('PUBLIC');
    const named = { ...READ(`${ARN}/*`), Principal: { AWS: ['arn:aws:iam::1:user/x'] } };
    const denial = { ...READ(`${ARN}/*`), Effect: 'Deny' };
    const nobody = { ...READ(`${ARN}/*`), Principal: null };
    const noPrincipal = { ...READ(`${ARN}/*`), Principal: { Service: 'x' } };
    const extra = { ...READ(`${ARN}/*`), NotResource: 'x' };
    for (const statement of [named, denial, nobody, noPrincipal, extra]) {
      const rules = rulesOf(COMMON, LIST, statement);
      expect(rules.rules()).toEqual([]);
      expect(JSON.parse(rules.toJson() as string).Statement).toContainEqual(statement);
    }
  });

  it('does not take bucket statements it cannot explain', () => {
    const other = (statement: unknown) => rulesOf(COMMON, LIST, statement, READ(`${ARN}/*`));
    const elsewhere = { ...LIST, Resource: ['arn:aws:s3:::other'] };
    const noAction = { ...ANONYMOUS, Resource: [ARN] };
    const unknownAction = { ...LIST, Action: ['s3:ListBucket', 's3:DeleteBucket'] };
    const conditionOnCommon = { ...COMMON, Condition: { StringEquals: { 'aws:SourceIp': '1.2.3.4' } } };
    const conditionOnMixed = { ...LIST, Action: ['s3:ListBucket', 's3:GetBucketLocation'], Condition: { StringEquals: { 's3:prefix': ['x'] } } };
    const strange = { ...LIST, Condition: { IpAddress: { 'aws:SourceIp': '1.2.3.4' } } };
    const twoConditions = { ...LIST, Condition: { StringEquals: { 's3:prefix': ['x'] }, StringLike: { 's3:prefix': ['y*'] } } };
    const twoKeys = { ...LIST, Condition: { StringEquals: { 's3:prefix': ['x'], 'aws:SourceIp': ['1.2.3.4'] } } };
    const otherOperator = { ...LIST, Condition: { StringNotEquals: { 's3:prefix': ['x'] } } };
    for (const statement of [elsewhere, noAction, unknownAction, conditionOnCommon, conditionOnMixed, strange, twoConditions, twoKeys, otherOperator]) {
      expect(JSON.parse(other(statement).toJson() as string).Statement).toContainEqual(statement);
    }
    // A mixed statement without a condition is fine: it lists everything and gives the location.
    expect(rulesOf({ ...LIST, Action: ['s3:ListBucket', 's3:GetBucketLocation'] }, READ(`${ARN}/*`)).rules()).toEqual([{ prefix: '', access: 'readonly' }]);
  });

  it('does not take object statements it cannot explain', () => {
    const odd = (statement: unknown) => JSON.parse(rulesOf(COMMON, LIST, LIST_MULTIPART, READ(`${ARN}/ok/*`), statement).toJson() as string).Statement;
    const partial = { ...ANONYMOUS, Action: ['s3:GetObject', 's3:PutObject'], Resource: [`${ARN}/*`] };
    const conditional = { ...READ(`${ARN}/*`), Condition: { StringEquals: { 'aws:SourceIp': '1.2.3.4' } } };
    const noResource = { ...READ(`${ARN}/*`), Resource: [] };
    const exact = READ(`${ARN}/exact.txt`);
    const elsewhere = READ('arn:aws:s3:::other/*');
    const wildcard = READ(`${ARN}/a*b/*`);
    const question = READ(`${ARN}/a?/*`);
    for (const statement of [partial, conditional, noResource, exact, elsewhere, wildcard, question]) {
      expect(odd(statement)).toContainEqual(statement);
    }
  });

  it('lists with patterns: a pattern covers what starts with it, a plain value only itself', () => {
    const covered = (listing: unknown, prefix: string) => rulesOf(COMMON, listing, READ(`${ARN}/${prefix}*`)).rules().length;
    const equals = (...values: string[]) => ({ ...LIST, Condition: { StringEquals: { 's3:prefix': values } } });
    const like = (...values: string[]) => ({ ...LIST, Condition: { StringLike: { 's3:prefix': values } } });
    expect(covered(equals('docs'), 'docs')).toBe(1);
    expect(covered(equals('docs'), 'docs/')).toBe(0);
    expect(covered(like('docs/*'), 'docs/')).toBe(1);
    expect(covered(like('docs/*'), 'docs/deep/')).toBe(1);
    expect(covered(like('docs/*'), 'other/')).toBe(0);
    expect(covered(like('docs/'), 'docs/')).toBe(0);
    expect(covered({ ...LIST, Condition: { StringEquals: { 's3:prefix': 'docs/' } } }, 'docs/')).toBe(1);
  });
});
