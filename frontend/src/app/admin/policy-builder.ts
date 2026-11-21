/** How much a permission set lets someone do with the objects it covers. */
export type AccessLevel = 'read' | 'readwrite' | 'write' | 'full';

export const ACCESS_LEVELS: AccessLevel[] = ['read', 'readwrite', 'write', 'full'];

/** What the simple editor of a permission set holds. */
export interface PolicySettings {
  level: AccessLevel;
  /** `all` covers every bucket, `some` only the ones in `buckets`. */
  scope: 'all' | 'some';
  buckets: string[];
  /** A folder inside the buckets, without the slash at the end; empty for the whole bucket. */
  prefix: string;
}

interface Statement {
  Effect: 'Allow';
  Action: string[];
  Resource: string[];
  Condition?: { StringLike: { 's3:prefix': string[] } };
}

export interface PolicyDocument {
  Version: string;
  Statement: Statement[];
}

const ARN = 'arn:aws:s3:::';
const VERSION = '2012-10-17';

const OBJECT_ACTIONS: Record<Exclude<AccessLevel, 'full'>, string[]> = {
  read: ['s3:GetObject'],
  readwrite: ['s3:GetObject', 's3:PutObject', 's3:DeleteObject', 's3:AbortMultipartUpload', 's3:ListMultipartUploadParts'],
  write: ['s3:PutObject', 's3:AbortMultipartUpload', 's3:ListMultipartUploadParts'],
};

/** A folder name as it goes into a resource: no leading slash, one slash at the end, empty for none. */
export function cleanPrefix(prefix: string): string {
  const trimmed = prefix.trim().replace(/^\/+/, '').replace(/\/+$/, '');
  return trimmed;
}

/** The permission set the simple editor describes, written the way the server reads it. */
export function buildPolicy(settings: PolicySettings): PolicyDocument {
  const names = settings.scope === 'all' ? ['*'] : settings.buckets;
  const prefix = cleanPrefix(settings.prefix);
  const folder = prefix === '' ? '' : `${prefix}/`;
  const bucketArns = names.map((name) => `${ARN}${name}`);
  const objectArns = names.map((name) => `${ARN}${name}/${folder}*`);

  if (settings.level === 'full' && prefix === '') {
    return { Version: VERSION, Statement: [{ Effect: 'Allow', Action: ['s3:*'], Resource: [...bucketArns, ...objectArns] }] };
  }
  const statements: Statement[] = [];
  const bucketActions = ['s3:GetBucketLocation'];
  if (settings.level !== 'read') {
    bucketActions.push('s3:ListBucketMultipartUploads');
  }
  statements.push({ Effect: 'Allow', Action: bucketActions, Resource: bucketArns });
  if (settings.level !== 'write') {
    const list: Statement = { Effect: 'Allow', Action: ['s3:ListBucket'], Resource: bucketArns };
    if (prefix !== '') {
      list.Condition = { StringLike: { 's3:prefix': [`${folder}*`] } };
    }
    statements.push(list);
  }
  statements.push({ Effect: 'Allow', Action: settings.level === 'full' ? ['s3:*'] : OBJECT_ACTIONS[settings.level], Resource: objectArns });
  return { Version: VERSION, Statement: statements };
}

/**
 * The settings of the simple editor that produce this permission set, or null when the set says more than the simple editor
 * can say (other actions, other effects, conditions of its own). It is decided by building the set again from the settings
 * that are guessed and comparing the two, so a set is only ever called simple when the editor would write it back unchanged.
 */
export function readPolicy(document: unknown): PolicySettings | null {
  const statements = (document as PolicyDocument | null)?.Statement;
  if (!Array.isArray(statements) || statements.length === 0) {
    return null;
  }
  const resources = statements.flatMap((statement) => (Array.isArray(statement?.Resource) ? statement.Resource : []));
  const withObjects = resources.filter((resource) => typeof resource === 'string' && resource.startsWith(ARN) && resource.slice(ARN.length).includes('/'));
  if (withObjects.length === 0) {
    return null;
  }
  const buckets: string[] = [];
  let prefix = '';
  for (const resource of withObjects) {
    const rest = resource.slice(ARN.length);
    const slash = rest.indexOf('/');
    const name = rest.slice(0, slash);
    const path = rest.slice(slash + 1);
    if (!path.endsWith('*')) {
      return null;
    }
    prefix = path.slice(0, -1).replace(/\/$/, '');
    if (!buckets.includes(name)) {
      buckets.push(name);
    }
  }
  const scope = buckets.includes('*') ? 'all' : 'some';
  const wanted = canonical(normalise(document as PolicyDocument));
  for (const level of ACCESS_LEVELS) {
    const settings: PolicySettings = { level, scope, buckets: scope === 'all' ? [] : buckets, prefix };
    if (canonical(buildPolicy(settings)) === wanted) {
      return settings;
    }
  }
  return null;
}

/** A text of the value that does not depend on the order of the keys, to compare two sets. */
function canonical(value: unknown): string {
  if (Array.isArray(value)) {
    return `[${value.map(canonical).join(',')}]`;
  }
  if (value !== null && typeof value === 'object') {
    return `{${Object.keys(value).sort().map((key) => `${JSON.stringify(key)}:${canonical((value as Record<string, unknown>)[key])}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

/** The set with the version filled in, so a set written without one still compares equal. */
function normalise(document: PolicyDocument): PolicyDocument {
  return { Version: document.Version ?? VERSION, Statement: document.Statement };
}

/** Reads the text of a permission set; the reason is set when it cannot be used. */
export function parsePolicyText(text: string): { document?: PolicyDocument; error?: string } {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (error) {
    return { error: error instanceof Error ? error.message : String(error) };
  }
  const statements = (parsed as PolicyDocument | null)?.Statement;
  if (typeof parsed !== 'object' || parsed === null || !Array.isArray(statements) || statements.length === 0) {
    return { error: 'Statement' };
  }
  return { document: parsed as PolicyDocument };
}

/** The rule for the name of a permission set. */
export function policyNameProblem(name: string): boolean {
  return !/^[A-Za-z0-9._-]{1,128}$/.test(name);
}
