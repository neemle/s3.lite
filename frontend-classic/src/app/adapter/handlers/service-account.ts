// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { ServiceAccount } from '../../api/models/service-account';
import { ServiceAccountCreds } from '../../api/models/service-account-creds';
import { ServiceAccounts } from '../../api/models/service-accounts';
import { Handler, Route } from '../console-call';
import { AccessKeyChanges, AccessKeyForm, credentialsOf, serviceAccountChangeOf, serviceAccountCreationOf, serviceAccountOf, serviceAccountRowOf } from '../identity/reshape';

/** An access key for the signed in user, with keys the server makes or the ones in the form. */
const createServiceAccount: Handler = async (call, client): Promise<ServiceAccountCreds> =>
  credentialsOf(await client.identity.addServiceAccount(serviceAccountCreationOf(call.body as AccessKeyForm)));

const listUserServiceAccounts: Handler = async (_call, client): Promise<ServiceAccounts> => (await client.identity.serviceAccounts()).map(serviceAccountRowOf);

const getServiceAccount: Handler = async (call, client): Promise<ServiceAccount> => serviceAccountOf(await client.identity.serviceAccount(call.params['access_key']));

const updateServiceAccount: Handler = async (call, client): Promise<undefined> => {
  const accessKey = call.params['access_key'];
  const current = await client.identity.serviceAccount(accessKey);
  await client.identity.changeServiceAccount(accessKey, serviceAccountChangeOf(call.body as AccessKeyChanges, current));
  return undefined;
};

const deleteServiceAccount: Handler = async (call, client): Promise<undefined> => {
  await client.identity.removeServiceAccount(call.params['access_key']);
  return undefined;
};

const deleteMultipleServiceAccounts: Handler = async (call, client): Promise<undefined> => {
  for (const accessKey of call.body as string[]) {
    await client.identity.removeServiceAccount(accessKey);
  }
  return undefined;
};

/** The operations of the "service-account" tag of the console API. */
export const serviceAccountRoutes: readonly Route[] = [
  { operation: 'CreateServiceAccountCreds', method: 'POST', pattern: '/service-account-credentials', handler: createServiceAccount },
  { operation: 'ListUserServiceAccounts', method: 'GET', pattern: '/service-accounts', handler: listUserServiceAccounts },
  { operation: 'CreateServiceAccount', method: 'POST', pattern: '/service-accounts', handler: createServiceAccount },
  { operation: 'DeleteServiceAccount', method: 'DELETE', pattern: '/service-accounts/{access_key}', handler: deleteServiceAccount },
  { operation: 'GetServiceAccount', method: 'GET', pattern: '/service-accounts/{access_key}', handler: getServiceAccount },
  { operation: 'UpdateServiceAccount', method: 'PUT', pattern: '/service-accounts/{access_key}', handler: updateServiceAccount },
  { operation: 'DeleteMultipleServiceAccounts', method: 'DELETE', pattern: '/service-accounts/delete-multi', handler: deleteMultipleServiceAccounts },
];
