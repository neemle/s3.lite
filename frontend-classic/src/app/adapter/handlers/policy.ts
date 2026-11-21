// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Route } from '../console-call';
import { unsupported } from '../unsupported';

/** The operations of the "policy" tag of the console API. */
export const policyRoutes: readonly Route[] = [
  unsupported('ListPolicies', 'GET', '/policies'),
  unsupported('AddPolicy', 'POST', '/policies'),
  unsupported('ListGroupsForPolicy', 'GET', '/policies/{policy}/groups'),
  unsupported('ListUsersForPolicy', 'GET', '/policies/{policy}/users'),
  unsupported('RemovePolicy', 'DELETE', '/policy/{name}'),
  unsupported('PolicyInfo', 'GET', '/policy/{name}'),
  unsupported('SetPolicy', 'PUT', '/set-policy'),
  unsupported('SetPolicyMultiple', 'PUT', '/set-policy-multi'),
  unsupported('GetSAUserPolicy', 'GET', '/user/{name}/policies'),
  unsupported('GetUserPolicy', 'GET', '/user/policy'),
];
