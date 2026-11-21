import { PolicySettings, buildPolicy, cleanPrefix, parsePolicyText, policyNameProblem, readPolicy } from './policy-builder';

const base: PolicySettings = { level: 'readwrite', scope: 'all', buckets: [], prefix: '' };

describe('buildPolicy', () => {
  it('lets read only users get and list objects, and nothing else', () => {
    const actions = buildPolicy({ ...base, level: 'read' }).Statement.flatMap((statement) => statement.Action);
    expect(actions).toContain('s3:GetObject');
    expect(actions).toContain('s3:ListBucket');
    expect(actions.some((action) => action === 's3:PutObject' || action === 's3:DeleteObject')).toBe(false);
  });

  it('lets write only users add objects without listing or reading them', () => {
    const actions = buildPolicy({ ...base, level: 'write' }).Statement.flatMap((statement) => statement.Action);
    expect(actions).toContain('s3:PutObject');
    expect(actions).not.toContain('s3:GetObject');
    expect(actions).not.toContain('s3:ListBucket');
  });

  it('names the buckets and the folder', () => {
    const policy = buildPolicy({ level: 'read', scope: 'some', buckets: ['photos', 'docs'], prefix: '/2024/' });
    const objects = policy.Statement.at(-1)!;
    expect(objects.Resource).toEqual(['arn:aws:s3:::photos/2024/*', 'arn:aws:s3:::docs/2024/*']);
    const list = policy.Statement.find((statement) => statement.Action.includes('s3:ListBucket'))!;
    expect(list.Condition?.StringLike['s3:prefix']).toEqual(['2024/*']);
  });

  it('uses one statement for everything in whole buckets', () => {
    const policy = buildPolicy({ level: 'full', scope: 'some', buckets: ['a'], prefix: '' });
    expect(policy.Statement).toHaveLength(1);
    expect(policy.Statement[0].Action).toEqual(['s3:*']);
    expect(policy.Statement[0].Resource).toEqual(['arn:aws:s3:::a', 'arn:aws:s3:::a/*']);
  });
});

describe('readPolicy', () => {
  it('reads back what buildPolicy wrote, for every level, scope and folder', () => {
    for (const level of ['read', 'readwrite', 'write', 'full'] as const) {
      for (const prefix of ['', 'logs/2024']) {
        for (const settings of [{ level, scope: 'all' as const, buckets: [], prefix }, { level, scope: 'some' as const, buckets: ['a', 'b'], prefix }]) {
          expect(readPolicy(buildPolicy(settings))).toEqual(settings);
        }
      }
    }
  });

  it('does not depend on the order of the keys', () => {
    const policy = JSON.parse(JSON.stringify(buildPolicy({ ...base, level: 'read' })));
    const shuffled = { Statement: policy.Statement.map((statement: object) => Object.fromEntries(Object.entries(statement).reverse())), Version: policy.Version };
    expect(readPolicy(shuffled)).toEqual({ ...base, level: 'read' });
  });

  it('refuses rules the simple editor cannot say', () => {
    expect(readPolicy({ Version: '2012-10-17', Statement: [{ Effect: 'Deny', Action: ['s3:*'], Resource: ['arn:aws:s3:::*/*'] }] })).toBeNull();
    expect(readPolicy({ Version: '2012-10-17', Statement: [{ Effect: 'Allow', Action: ['admin:*'] }] })).toBeNull();
    expect(readPolicy({ Statement: [] })).toBeNull();
    expect(readPolicy(null)).toBeNull();
    const extra = buildPolicy(base);
    extra.Statement.push({ Effect: 'Allow', Action: ['s3:GetObject'], Resource: ['arn:aws:s3:::x/*'] });
    expect(readPolicy(extra)).toBeNull();
  });
});

describe('parsePolicyText', () => {
  it('accepts a document with statements', () => {
    expect(parsePolicyText('{"Version":"2012-10-17","Statement":[{"Effect":"Allow"}]}').document).toBeDefined();
  });

  it('tells why a text is not usable', () => {
    expect(parsePolicyText('{').error).toBeTruthy();
    expect(parsePolicyText('{"Version":"x"}').error).toBe('Statement');
    expect(parsePolicyText('[]').error).toBe('Statement');
  });
});

describe('names', () => {
  it('cleans a folder', () => {
    expect(cleanPrefix(' /a/b/ ')).toBe('a/b');
    expect(cleanPrefix('')).toBe('');
  });

  it('checks the name of a permission set', () => {
    expect(policyNameProblem('reader-1')).toBe(false);
    expect(policyNameProblem('')).toBe(true);
    expect(policyNameProblem('has space')).toBe(true);
  });
});
