// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { LoginDetails } from '../../api/models/login-details';
import { LoginRequest } from '../../api/models/login-request';
import { SessionResponse } from '../../api/models/session-response';
import { ConsoleCall, Handler, Route } from '../console-call';
import { ServerClient } from '../server-client';
import { DEFAULT_REGION } from '../signing/credential-store';
import { ApiError } from '../signing/signed-http';
import { unsupported } from '../unsupported';

/** The one way to sign in is the form with the access key and the secret key: no single sign-on yet. */
const LOGIN_DETAILS: LoginDetails = { loginStrategy: 'form', redirectRules: [], isK8S: false, animatedLogin: false };

const REFUSED_LOGIN = 'Invalid login: the access key or the secret key is wrong';

interface ServerInfo {
  servers?: unknown[];
}

interface IdentityProvider {
  enabled?: boolean;
}

function loginDetail(): Promise<LoginDetails> {
  return Promise.resolve({ ...LOGIN_DETAILS });
}

/** Signs in with the long-term key pair; a signed read of the account proves the pair, nothing else is stored on the server. */
const login: Handler = async (call: ConsoleCall, client: ServerClient) => {
  const { accessKey, secretKey } = (call.body ?? {}) as LoginRequest;
  if (!accessKey || !secretKey) {
    throw new ApiError(401, REFUSED_LOGIN);
  }
  client.credentials.signIn({ accessKey, secretKey, endpoint: '', region: DEFAULT_REGION });
  try {
    await client.admin.account();
  } catch (error) {
    client.credentials.signOut();
    throw error instanceof ApiError && (error.status === 401 || error.status === 403) ? new ApiError(401, REFUSED_LOGIN) : error;
  }
  return undefined;
};

const logout: Handler = (_call, client) => {
  client.credentials.signOut();
  return Promise.resolve(undefined);
};

/** Is the session still good? The effective policy of the account gives the permissions; probes tell which optional parts the server has. */
const sessionCheck: Handler = async (_call, client): Promise<SessionResponse> => {
  if (!client.credentials.signedIn()) {
    throw new ApiError(401, 'Not signed in');
  }
  const [account, kms, ldap, info] = await Promise.all([
    client.admin.account(),
    client.admin.probe('/api/v1/kms/status'),
    client.admin.probe<IdentityProvider[]>('/api/v1/identity-providers/ldap'),
    client.admin.probe<ServerInfo>('/api/v1/info'),
  ]);
  const features = [...(kms ? ['kms'] : []), ...(ldap?.some((provider) => provider.enabled) ? ['ldap-idp'] : [])];
  return {
    status: 'ok',
    operator: false,
    permissions: client.grants.build(account.Policy) as Record<string, string[]>,
    features,
    serverEndPoint: client.credentials.origin(),
    distributedMode: (info?.servers?.length ?? 0) > 1,
  };
};

export const authRoutes: readonly Route[] = [
  { operation: 'LoginDetail', method: 'GET', pattern: '/login', handler: loginDetail },
  { operation: 'Login', method: 'POST', pattern: '/login', handler: login },
  unsupported('LoginOauth2Auth', 'POST', '/login/oauth2/auth', 'Single sign-on is not available in this console yet'),
  { operation: 'Logout', method: 'POST', pattern: '/logout', handler: logout },
  { operation: 'SessionCheck', method: 'GET', pattern: '/session', handler: sessionCheck },
];
