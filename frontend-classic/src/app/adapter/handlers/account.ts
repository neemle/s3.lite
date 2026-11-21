// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { AccountChangePasswordRequest } from '../../api/models/account-change-password-request';
import { ChangeUserPasswordRequest } from '../../api/models/change-user-password-request';
import { Handler, Route } from '../console-call';
import { ApiError } from '../signing/signed-http';

/** The signed in user changes its own secret key; the session goes on with the new one. */
const accountChangePassword: Handler = async (call, client): Promise<undefined> => {
  const { current_secret_key: current, new_secret_key: replacement } = call.body as AccountChangePasswordRequest;
  const session = client.credentials.session();
  if (!session) {
    throw new ApiError(401, 'not signed in');
  }
  if (current !== session.secretKey) {
    throw new ApiError(400, 'The current secret key is not correct');
  }
  // A user that is signed in is enabled.
  await client.identity.putUser(session.accessKey, replacement, 'enabled');
  client.credentials.signIn({ ...session, secretKey: replacement });
  return undefined;
};

/** An administrator sets the secret key of a user. */
const changeUserPassword: Handler = async (call, client): Promise<undefined> => {
  const { selectedUser, newSecretKey } = call.body as ChangeUserPasswordRequest;
  const { status } = await client.identity.user(selectedUser);
  await client.identity.putUser(selectedUser, newSecretKey, status ?? 'enabled');
  return undefined;
};

/** The operations of the "account" tag of the console API. */
export const accountRoutes: readonly Route[] = [
  { operation: 'AccountChangePassword', method: 'POST', pattern: '/account/change-password', handler: accountChangePassword },
  { operation: 'ChangeUserPassword', method: 'POST', pattern: '/account/change-user-password', handler: changeUserPassword },
];
