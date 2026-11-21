// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { ApiError } from '../signing/signed-http';

/** What an anonymous visitor may do below a prefix. */
export type AccessLevel = 'readonly' | 'writeonly' | 'readwrite';

/** One anonymous access rule: the prefix is empty for the whole bucket. */
export interface AccessRule {
  prefix: string;
  access: AccessLevel;
}

/** How the console classes the policy of a bucket as a whole. */
export type BucketAccessKind = 'PRIVATE' | 'PUBLIC' | 'CUSTOM';

/** A statement of a bucket policy; only the keys the rules look at are named. */
interface Statement {
  Effect?: string;
  Principal?: unknown;
  Action?: string | string[];
  Resource?: string | string[];
  Condition?: Record<string, Record<string, string | string[]>>;
  [other: string]: unknown;
}

const RESOURCE_PREFIX = 'arn:aws:s3:::';
const COMMON_BUCKET_ACTIONS = ['s3:GetBucketLocation'];
const READ_BUCKET_ACTIONS = ['s3:ListBucket'];
const WRITE_BUCKET_ACTIONS = ['s3:ListBucketMultipartUploads'];
const READ_OBJECT_ACTIONS = ['s3:GetObject'];
const WRITE_OBJECT_ACTIONS = ['s3:AbortMultipartUpload', 's3:DeleteObject', 's3:ListMultipartUploadParts', 's3:PutObject'];
const PREFIX_KEY = 's3:prefix';

function listOf(value: string | string[] | undefined): string[] {
  return value === undefined ? [] : [value].flat();
}

function sameSet(left: readonly string[], right: readonly string[]): boolean {
  return left.length === right.length && right.every((entry) => left.includes(entry));
}

function isAnonymous(statement: Statement): boolean {
  const principal = statement.Principal;
  const names = typeof principal === 'object' && principal !== null ? (principal as { AWS?: string | string[] }).AWS : (principal as string | undefined);
  return statement.Effect === 'Allow' && listOf(names).includes('*');
}

/** Which prefixes the anonymous `ListBucket` statements of a bucket let a visitor list. */
class ListingCover {
  private all = false;
  private readonly exact = new Set<string>();
  private readonly patterns: string[] = [];

  /** Takes the statement in when it lists with no condition or with a plain `s3:prefix` one; false when it is something else. */
  take(statement: Statement): boolean {
    const conditions = Object.entries(statement.Condition ?? {});
    if (conditions.length === 0) {
      this.all = true;
      return true;
    }
    const [[operator, values]] = conditions;
    if (conditions.length > 1 || Object.keys(values).join() !== PREFIX_KEY || (operator !== 'StringEquals' && operator !== 'StringLike')) {
      return false;
    }
    const prefixes = listOf(values[PREFIX_KEY]);
    if (operator === 'StringEquals') {
      prefixes.forEach((prefix) => this.exact.add(prefix));
    } else {
      this.patterns.push(...prefixes.filter((pattern) => pattern.endsWith('*')).map((pattern) => pattern.slice(0, -1)));
    }
    return true;
  }

  covers(prefix: string): boolean {
    return this.all || this.exact.has(prefix) || this.patterns.some((start) => prefix.startsWith(start));
  }
}

/** The statements of a policy sorted into what the rules explain and what they leave alone. */
class StatementSorter {
  readonly listing = new ListingCover();
  commonBucket = false;
  writeListing = false;
  readonly objectGrants = new Map<string, { read: boolean; write: boolean; statement: Statement }[]>();
  readonly others: Statement[] = [];

  constructor(private readonly bucketResource: string) {}

  sort(statement: Statement): void {
    if (!isAnonymous(statement) || Object.keys(statement).some((key) => !['Effect', 'Principal', 'Action', 'Resource', 'Condition', 'Sid'].includes(key))) {
      this.others.push(statement);
    } else if (!this.takeBucketStatement(statement) && !this.takeObjectStatement(statement)) {
      this.others.push(statement);
    }
  }

  private takeBucketStatement(statement: Statement): boolean {
    const actions = listOf(statement.Action);
    const known = [...COMMON_BUCKET_ACTIONS, ...READ_BUCKET_ACTIONS, ...WRITE_BUCKET_ACTIONS];
    if (!sameSet(listOf(statement.Resource), [this.bucketResource]) || actions.length === 0 || !actions.every((action) => known.includes(action))) {
      return false;
    }
    const lists = actions.includes(READ_BUCKET_ACTIONS[0]);
    // A condition is understood only on a statement that is about listing alone.
    if ((statement.Condition && !(lists && actions.length === 1)) || (lists && !this.listing.take(statement))) {
      return false;
    }
    this.commonBucket ||= actions.includes(COMMON_BUCKET_ACTIONS[0]);
    this.writeListing ||= actions.includes(WRITE_BUCKET_ACTIONS[0]);
    return true;
  }

  private takeObjectStatement(statement: Statement): boolean {
    const objectStart = `${this.bucketResource}/`;
    const resources = listOf(statement.Resource);
    const actions = listOf(statement.Action);
    const both = [...READ_OBJECT_ACTIONS, ...WRITE_OBJECT_ACTIONS];
    const read = sameSet(actions, READ_OBJECT_ACTIONS) || sameSet(actions, both);
    const write = sameSet(actions, WRITE_OBJECT_ACTIONS) || sameSet(actions, both);
    const prefixes = resources.map((resource) => (resource.startsWith(objectStart) && resource.endsWith('*') ? resource.slice(objectStart.length, -1) : null));
    if (statement.Condition || (!read && !write) || resources.length === 0 || prefixes.some((prefix) => prefix === null || /[*?]/.test(prefix))) {
      return false;
    }
    for (const prefix of prefixes as string[]) {
      this.objectGrants.set(prefix, [...(this.objectGrants.get(prefix) ?? []), { read, write, statement }]);
    }
    return true;
  }
}

/**
 * The anonymous access rules of a bucket policy, in the way `mc anonymous` and the classic console knew them: per prefix
 * read only, write only or read and write. A rule is the object statement of its prefix together with the bucket level
 * statements that make it usable (`GetBucketLocation`, `ListBucket` for a reader, `ListBucketMultipartUploads` for a
 * writer). Statements that are not part of such a rule (denials, other principals, conditions, other actions) are kept
 * as they are, so editing a rule never destroys a hand written policy. The object is immutable: `with` and `without`
 * give a new one.
 */
export class PolicyRules {
  private constructor(
    private readonly bucket: string,
    private readonly levels: ReadonlyMap<string, AccessLevel>,
    private readonly others: readonly Statement[],
  ) {}

  /** The rules of the bucket with no policy at all. */
  static none(bucket: string): PolicyRules {
    return new PolicyRules(bucket, new Map(), []);
  }

  /** Reads the policy document (null for a bucket without a policy). */
  static parse(bucket: string, text: string | null): PolicyRules {
    if (text === null) {
      return PolicyRules.none(bucket);
    }
    const statements = PolicyRules.statementsOf(text);
    const bucketResource = RESOURCE_PREFIX + bucket;
    const sorter = new StatementSorter(bucketResource);
    statements.forEach((statement) => sorter.sort(statement));
    const levels = new Map<string, AccessLevel>();
    const others = [...sorter.others];
    for (const [prefix, grants] of sorter.objectGrants) {
      const read = grants.some((grant) => grant.read);
      const write = grants.some((grant) => grant.write);
      // A grant without the bucket statements around it is not a rule the console could show or keep alive.
      const usable = sorter.commonBucket && (!read || sorter.listing.covers(prefix)) && (!write || sorter.writeListing);
      if (usable) {
        levels.set(prefix, read && write ? 'readwrite' : read ? 'readonly' : 'writeonly');
      } else {
        others.push(...grants.map((grant) => grant.statement));
      }
    }
    // Without a rule the bucket statements explain nothing: they stay as they were.
    return levels.size === 0 ? new PolicyRules(bucket, levels, statements) : new PolicyRules(bucket, levels, others);
  }

  private static statementsOf(text: string): Statement[] {
    let parsed: { Statement?: Statement | Statement[] };
    try {
      parsed = JSON.parse(text) as { Statement?: Statement | Statement[] };
    } catch {
      throw new ApiError(400, 'The policy is not valid JSON');
    }
    return listOf(parsed.Statement as unknown as string | string[] | undefined) as unknown as Statement[];
  }

  /** The rules, the whole bucket first, then the prefixes in order. */
  rules(): AccessRule[] {
    return [...this.levels].map(([prefix, access]) => ({ prefix, access })).sort((left, right) => left.prefix.localeCompare(right.prefix));
  }

  /** Gives the prefix this access (the whole bucket is the empty prefix). */
  with(prefix: string, access: AccessLevel): PolicyRules {
    return new PolicyRules(this.bucket, new Map(this.levels).set(prefix, access), this.others);
  }

  /** Takes the rule of the prefix away. */
  without(prefix: string): PolicyRules {
    const levels = new Map(this.levels);
    levels.delete(prefix);
    return new PolicyRules(this.bucket, levels, this.others);
  }

  /** Private (no policy), public (the whole bucket readable and nothing else) or custom. */
  kind(): BucketAccessKind {
    if (this.levels.size === 0 && this.others.length === 0) {
      return 'PRIVATE';
    }
    return this.levels.size === 1 && this.levels.get('') === 'readonly' && this.others.length === 0 ? 'PUBLIC' : 'CUSTOM';
  }

  /** The policy document, or null when nothing is left in it (the bucket policy is then deleted). */
  toJson(): string | null {
    const statements = [...this.bucketStatements(), ...this.objectStatements(), ...this.others];
    return statements.length === 0 ? null : JSON.stringify({ Version: '2012-10-17', Statement: statements });
  }

  private bucketStatements(): Statement[] {
    const rules = this.rules();
    if (rules.length === 0) {
      return [];
    }
    const resource = [RESOURCE_PREFIX + this.bucket];
    const anonymous = { Effect: 'Allow', Principal: { AWS: ['*'] }, Resource: resource };
    const statements: Statement[] = [{ ...anonymous, Action: COMMON_BUCKET_ACTIONS }];
    const readers = rules.filter((rule) => rule.access !== 'writeonly').map((rule) => rule.prefix);
    if (rules.some((rule) => rule.access !== 'readonly')) {
      statements.push({ ...anonymous, Action: WRITE_BUCKET_ACTIONS });
    }
    if (readers.length > 0) {
      const listing: Statement = { ...anonymous, Action: READ_BUCKET_ACTIONS };
      // One reader of the whole bucket lists everything; otherwise a visitor lists below the prefixes that are open to reading.
      statements.push(readers.includes('') ? listing : { ...listing, Condition: { StringLike: { [PREFIX_KEY]: readers.map((prefix) => `${prefix}*`) } } });
    }
    return statements;
  }

  private objectStatements(): Statement[] {
    const actionsOf: Record<AccessLevel, string[]> = {
      readonly: READ_OBJECT_ACTIONS,
      writeonly: WRITE_OBJECT_ACTIONS,
      readwrite: [...READ_OBJECT_ACTIONS, ...WRITE_OBJECT_ACTIONS],
    };
    return this.rules().map((rule) => ({
      Effect: 'Allow',
      Principal: { AWS: ['*'] },
      Action: actionsOf[rule.access],
      Resource: [`${RESOURCE_PREFIX}${this.bucket}/${rule.prefix}*`],
    }));
  }
}
