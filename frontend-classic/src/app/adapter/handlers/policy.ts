// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { AUserPolicyResponse } from '../../api/models/a-user-policy-response';
import { AddPolicyRequest } from '../../api/models/add-policy-request';
import { ListPoliciesResponse } from '../../api/models/list-policies-response';
import { Policy } from '../../api/models/policy';
import { SetPolicyMultipleNameRequest } from '../../api/models/set-policy-multiple-name-request';
import { SetPolicyNameRequest } from '../../api/models/set-policy-name-request';
import { Handler, Route } from '../console-call';
import { documentOf, policyOf } from '../identity/reshape';
import { ServerClient } from '../server-client';
import { ApiError } from '../signing/signed-http';

/** The policies with their documents, by name; the policies that give access to a bucket when one is named. */
export async function listPoliciesOf(client: ServerClient, bucket?: string): Promise<ListPoliciesResponse> {
  const documents = await client.identity.policies(bucket);
  const policies = Object.entries(documents)
    .sort(([left], [right]) => left.localeCompare(right))
    .map(([name, document]) => policyOf(name, document));
  return { policies, total: policies.length };
}

const listPolicies: Handler = (_call, client): Promise<ListPoliciesResponse> => listPoliciesOf(client);

const policyInfo: Handler = async (call, client): Promise<Policy> => {
  const name = call.params['name'];
  return policyOf(name, await client.identity.policy(name));
};

/** Makes the policy, or replaces its document when the name is taken (the server does the same). */
const addPolicy: Handler = async (call, client): Promise<Policy> => {
  const { name, policy } = call.body as AddPolicyRequest;
  const document = documentOf(policy);
  if (document === undefined) {
    throw new ApiError(400, 'The policy cannot be empty');
  }
  await client.identity.putPolicy(name, document);
  return { name, policy };
};

const removePolicy: Handler = async (call, client): Promise<undefined> => {
  await client.identity.removePolicy(call.params['name']);
  return undefined;
};

const listUsersForPolicy: Handler = async (call, client): Promise<string[]> => {
  const { policyMappings } = await client.identity.policyEntities({ policy: call.params['policy'] });
  return policyMappings?.flatMap((mapping) => mapping.users ?? []) ?? [];
};

const listGroupsForPolicy: Handler = async (call, client): Promise<string[]> => {
  const { policyMappings } = await client.identity.policyEntities({ policy: call.params['policy'] });
  return policyMappings?.flatMap((mapping) => mapping.groups ?? []) ?? [];
};

/** Gives the user or the group exactly these policies. */
const setPolicy: Handler = async (call, client): Promise<undefined> => {
  const { entityName, entityType, name } = call.body as SetPolicyNameRequest;
  await client.identity.setPolicies(entityName, entityType === 'group', name);
  return undefined;
};

/** The same policies for every named user and group. */
const setPolicyMultiple: Handler = async (call, client): Promise<undefined> => {
  const { name, users, groups } = call.body as SetPolicyMultipleNameRequest;
  const policies = name ?? [];
  for (const user of users ?? []) {
    await client.identity.setPolicies(user, false, policies);
  }
  for (const group of groups ?? []) {
    await client.identity.setPolicies(group, true, policies);
  }
  return undefined;
};

/** What the named user may do through its policies and the ones of its groups, as one policy document. */
const getSaUserPolicy: Handler = async (call, client): Promise<AUserPolicyResponse> => ({ policy: await client.effectivePolicy.ofUser(call.params['name']) });

/** What the signed in user may do, as policy text: the starting point of a restricted access key. */
const getUserPolicy: Handler = async (_call, client): Promise<string> => JSON.stringify((await client.admin.account()).Policy ?? {});

/** The operations of the "policy" tag of the console API. */
export const policyRoutes: readonly Route[] = [
  { operation: 'ListPolicies', method: 'GET', pattern: '/policies', handler: listPolicies },
  { operation: 'AddPolicy', method: 'POST', pattern: '/policies', handler: addPolicy },
  { operation: 'ListGroupsForPolicy', method: 'GET', pattern: '/policies/{policy}/groups', handler: listGroupsForPolicy },
  { operation: 'ListUsersForPolicy', method: 'GET', pattern: '/policies/{policy}/users', handler: listUsersForPolicy },
  { operation: 'RemovePolicy', method: 'DELETE', pattern: '/policy/{name}', handler: removePolicy },
  { operation: 'PolicyInfo', method: 'GET', pattern: '/policy/{name}', handler: policyInfo },
  { operation: 'SetPolicy', method: 'PUT', pattern: '/set-policy', handler: setPolicy },
  { operation: 'SetPolicyMultiple', method: 'PUT', pattern: '/set-policy-multi', handler: setPolicyMultiple },
  { operation: 'GetSAUserPolicy', method: 'GET', pattern: '/user/{name}/policies', handler: getSaUserPolicy },
  { operation: 'GetUserPolicy', method: 'GET', pattern: '/user/policy', handler: getUserPolicy },
];
