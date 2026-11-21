// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { ListAccessRulesResponse } from '../../api/models/list-access-rules-response';
import { PrefixAccessPair } from '../../api/models/prefix-access-pair';
import { PrefixWrapper } from '../../api/models/prefix-wrapper';
import { SetBucketPolicyRequest } from '../../api/models/set-bucket-policy-request';
import { Handler, Route } from '../console-call';
import { AccessLevel, PolicyRules } from '../policy/policy-rules';
import { ServerClient } from '../server-client';
import { ApiError } from '../signing/signed-http';
import { readBucket } from './bucket-info';

const LEVELS: readonly string[] = ['readonly', 'writeonly', 'readwrite'] satisfies AccessLevel[];

/** The prefix of a rule as the screens write it: the whole bucket is `/`, a trailing `*` is optional. */
class RulePrefix {
  static readonly WHOLE_BUCKET = '/';

  static fromInput(text: string): string {
    const prefix = text.trim();
    return prefix === RulePrefix.WHOLE_BUCKET || prefix === '*' ? '' : prefix.replace(/\*$/, '');
  }

  static toDisplay(prefix: string): string {
    return prefix || RulePrefix.WHOLE_BUCKET;
  }
}

async function currentRules(client: ServerClient, bucket: string): Promise<PolicyRules> {
  return PolicyRules.parse(bucket, await client.s3.bucketPolicy(bucket));
}

/** Writes the rules back as the bucket policy; a policy with nothing left in it is deleted. */
async function saveRules(client: ServerClient, bucket: string, rules: PolicyRules): Promise<true> {
  const policy = rules.toJson();
  await (policy === null ? client.s3.deleteBucketPolicy(bucket) : client.s3.setBucketPolicy(bucket, policy));
  return true;
}

/** Private removes the policy, public lets anyone read, custom takes the policy document as it is. */
const bucketSetPolicy: Handler = async (call, client) => {
  const name = call.params['name'];
  const { access, definition } = call.body as SetBucketPolicyRequest;
  if (access === 'PRIVATE') {
    await client.s3.deleteBucketPolicy(name);
  } else if (access === 'PUBLIC') {
    await saveRules(client, name, PolicyRules.none(name).with('', 'readonly'));
  } else {
    // The document must be JSON; the server judges the rest.
    PolicyRules.parse(name, definition ?? '');
    await client.s3.setBucketPolicy(name, definition as string);
  }
  return readBucket(client, name);
};

const listAccessRules: Handler = async (call, client): Promise<ListAccessRulesResponse> => {
  const accessRules = (await currentRules(client, call.params['bucket'])).rules().map((rule) => ({ prefix: RulePrefix.toDisplay(rule.prefix), access: rule.access }));
  return { accessRules, total: accessRules.length };
};

const setAccessRule: Handler = async (call, client) => {
  const bucket = call.params['bucket'];
  const { prefix, access } = call.body as PrefixAccessPair;
  if (!LEVELS.includes(access ?? '')) {
    throw new ApiError(400, 'The access of a rule is readonly, writeonly or readwrite');
  }
  return saveRules(client, bucket, (await currentRules(client, bucket)).with(RulePrefix.fromInput(prefix ?? ''), access as AccessLevel));
};

const deleteAccessRule: Handler = async (call, client) => {
  const bucket = call.params['bucket'];
  const { prefix } = call.body as PrefixWrapper;
  return saveRules(client, bucket, (await currentRules(client, bucket)).without(RulePrefix.fromInput(prefix ?? '')));
};

/** The anonymous access of a bucket: the policy as a whole and the rules per prefix. */
export const bucketAccessRoutes: readonly Route[] = [
  { operation: 'BucketSetPolicy', method: 'PUT', pattern: '/buckets/{name}/set-policy', handler: bucketSetPolicy },
  { operation: 'ListAccessRulesWithBucket', method: 'GET', pattern: '/bucket/{bucket}/access-rules', handler: listAccessRules },
  { operation: 'SetAccessRuleWithBucket', method: 'PUT', pattern: '/bucket/{bucket}/access-rules', handler: setAccessRule },
  { operation: 'DeleteAccessRuleWithBucket', method: 'DELETE', pattern: '/bucket/{bucket}/access-rules', handler: deleteAccessRule },
];
