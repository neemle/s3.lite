// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { AddUserRequest } from '../../api/models/add-user-request';
import { BulkUserGroups } from '../../api/models/bulk-user-groups';
import { ListUsersResponse } from '../../api/models/list-users-response';
import { ServiceAccountCreds } from '../../api/models/service-account-creds';
import { ServiceAccounts } from '../../api/models/service-accounts';
import { UpdateUser } from '../../api/models/update-user';
import { UpdateUserGroupsBody } from '../../api/models/update-user-groups-body';
import { User } from '../../api/models/user';
import { UserServiceAccountSummary } from '../../api/models/user-service-account-summary';
import { Handler, Route } from '../console-call';
import { AccessKeyForm, credentialsOf, serviceAccountCreationOf, serviceAccountRowOf, userOf } from '../identity/reshape';
import { ServerClient } from '../server-client';

const ENABLED = 'enabled';

/** The user as the console shows it, read from the server after a change. */
async function readUser(client: ServerClient, accessKey: string): Promise<User> {
  return userOf(accessKey, await client.identity.user(accessKey));
}

const listUsers: Handler = async (_call, client): Promise<ListUsersResponse> => {
  const users = await client.identity.users();
  return { users: Object.entries(users).map(([accessKey, record]) => userOf(accessKey, record)) };
};

const getUserInfo: Handler = (call, client): Promise<User> => readUser(client, call.params['name']);

/** Makes the user, then puts it in its groups and gives it its policies; a user that could not be made whole is taken back. */
const addUser: Handler = async (call, client): Promise<User> => {
  const { accessKey, secretKey, groups, policies } = call.body as AddUserRequest;
  await client.identity.putUser(accessKey, secretKey, ENABLED);
  try {
    for (const group of groups ?? []) {
      await client.identity.changeMembers(group, [accessKey], false);
    }
    if (policies?.length) {
      await client.identity.setPolicies(accessKey, false, policies);
    }
  } catch (error) {
    await client.identity.removeUser(accessKey).catch(() => undefined);
    throw error;
  }
  return readUser(client, accessKey);
};

const updateUserInfo: Handler = async (call, client): Promise<User> => {
  const name = call.params['name'];
  const { status, groups } = call.body as UpdateUser;
  if (status !== (await client.identity.user(name)).status) {
    await client.identity.setUserStatus(name, status);
  }
  await client.memberships.setGroupsOfUser(name, groups ?? []);
  return readUser(client, name);
};

const updateUserGroups: Handler = async (call, client): Promise<User> => {
  const name = call.params['name'];
  await client.memberships.setGroupsOfUser(name, (call.body as UpdateUserGroupsBody).groups ?? []);
  return readUser(client, name);
};

/** Adds every user to every group. */
const bulkUpdateUsersGroups: Handler = async (call, client): Promise<undefined> => {
  const { users, groups } = call.body as BulkUserGroups;
  for (const group of groups) {
    await client.identity.changeMembers(group, users, false);
  }
  return undefined;
};

const removeUser: Handler = async (call, client): Promise<undefined> => {
  await client.identity.removeUser(call.params['name']);
  return undefined;
};

/** Which of the users have access keys, and how many: what would be deleted with them. */
const checkUserServiceAccounts: Handler = async (call, client): Promise<UserServiceAccountSummary> => {
  const userServiceAccountList = [];
  for (const userName of call.body as string[]) {
    const numSAs = (await client.identity.serviceAccounts(userName)).length;
    if (numSAs > 0) {
      userServiceAccountList.push({ userName, numSAs });
    }
  }
  return { hasSA: userServiceAccountList.length > 0, userServiceAccountList };
};

const listAUserServiceAccounts: Handler = async (call, client): Promise<ServiceAccounts> =>
  (await client.identity.serviceAccounts(call.params['name'])).map(serviceAccountRowOf);

/** An access key for the named user, with keys the server makes or the ones in the form. */
const createServiceAccountForUser: Handler = async (call, client): Promise<ServiceAccountCreds> =>
  credentialsOf(await client.identity.addServiceAccount(serviceAccountCreationOf(call.body as AccessKeyForm, call.params['name'])));

/** The operations of the "user" tag of the console API. */
export const userRoutes: readonly Route[] = [
  { operation: 'RemoveUser', method: 'DELETE', pattern: '/user/{name}', handler: removeUser },
  { operation: 'GetUserInfo', method: 'GET', pattern: '/user/{name}', handler: getUserInfo },
  { operation: 'UpdateUserInfo', method: 'PUT', pattern: '/user/{name}', handler: updateUserInfo },
  { operation: 'UpdateUserGroups', method: 'PUT', pattern: '/user/{name}/groups', handler: updateUserGroups },
  { operation: 'CreateServiceAccountCredentials', method: 'POST', pattern: '/user/{name}/service-account-credentials', handler: createServiceAccountForUser },
  { operation: 'ListAUserServiceAccounts', method: 'GET', pattern: '/user/{name}/service-accounts', handler: listAUserServiceAccounts },
  { operation: 'CreateAUserServiceAccount', method: 'POST', pattern: '/user/{name}/service-accounts', handler: createServiceAccountForUser },
  { operation: 'ListUsers', method: 'GET', pattern: '/users', handler: listUsers },
  { operation: 'AddUser', method: 'POST', pattern: '/users', handler: addUser },
  { operation: 'BulkUpdateUsersGroups', method: 'PUT', pattern: '/users-groups-bulk', handler: bulkUpdateUsersGroups },
  { operation: 'CheckUserServiceAccounts', method: 'POST', pattern: '/users/service-accounts', handler: checkUserServiceAccounts },
];
