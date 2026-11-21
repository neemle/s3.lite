// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { HttpClient, HttpErrorResponse, provideHttpClient, withInterceptors } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { firstValueFrom } from 'rxjs';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { provideApiConfiguration } from '../api/api-configuration';
import { AuthService } from '../api/services/auth.service';
import { BucketService } from '../api/services/bucket.service';
import { ConsoleCall, Route } from './console-call';
import { CONSOLE_ROUTE_LIST } from './console-api-router';
import { consoleApiInterceptor } from './console-api.interceptor';
import accountAdmin from './fixtures/account-admin.json';
import errorBadSecret from './fixtures/error-bad-secret.json';
import ldapProviders from './fixtures/ldap-providers.json';
import serverInfo from './fixtures/server-info.json';

const ROOT = '/_console/console-api';

function setup(routes?: readonly Route[]): void {
  sessionStorage.clear();
  TestBed.resetTestingModule();
  TestBed.configureTestingModule({
    providers: [
      provideHttpClient(withInterceptors([consoleApiInterceptor])),
      provideHttpClientTesting(),
      provideApiConfiguration(ROOT),
      ...(routes ? [{ provide: CONSOLE_ROUTE_LIST, useValue: routes }] : []),
    ],
  });
}

/** The live server as recorded: answers by path, and checks that every call is signed. */
function stubServer(accountStatus = 200): ReturnType<typeof vi.fn> {
  const answers: Record<string, [number, unknown]> = {
    '/api/v1/account': accountStatus === 200 ? [200, accountAdmin] : [errorBadSecret.status, errorBadSecret.body],
    '/api/v1/identity-providers/ldap': [200, ldapProviders],
    '/api/v1/info': [200, serverInfo],
  };
  const fetcher = vi.fn((input: URL | string, init?: RequestInit) => {
    const headers = init?.headers as Record<string, string>;
    expect(headers['Authorization']).toMatch(/^AWS4-HMAC-SHA256 Credential=admin\//);
    const [status, body] = answers[new URL(input).pathname] ?? [501, { error: 'KMS is not configured' }];
    return Promise.resolve(new Response(JSON.stringify(body), { status }));
  });
  vi.stubGlobal('fetch', fetcher);
  return fetcher;
}

describe('the console API interceptor with the generated client', () => {
  beforeEach(() => setup());
  afterEach(() => vi.unstubAllGlobals());

  it('signs in, checks the session and lists the buckets without a request leaving the browser unsigned', async () => {
    const fetcher = stubServer();
    const auth = TestBed.inject(AuthService);
    expect(await auth.loginDetail()).toMatchObject({ loginStrategy: 'form' });
    await auth.login({ body: { accessKey: 'admin', secretKey: 'adminadmin1234' } });
    const session = await auth.sessionCheck();
    expect(session.permissions?.['console-ui']).toContain('admin:*');
    expect(session.features).toEqual([]);
    const buckets = await TestBed.inject(BucketService).listBuckets();
    expect(buckets.buckets?.map((bucket) => bucket.name)).toEqual(['alpha', 'beta-lock']);
    const paths = fetcher.mock.calls.map(([url]) => new URL(url as string).pathname);
    expect(paths.every((path) => path.startsWith('/api/v1/'))).toBe(true);
    await auth.logout({ body: {} });
    await expect(auth.sessionCheck()).rejects.toMatchObject({ status: 401 });
  });

  it('turns a refused login into an error with the old ApiError body', async () => {
    stubServer(403);
    const failure = await TestBed.inject(AuthService)
      .login({ body: { accessKey: 'admin', secretKey: 'wrong' } })
      .catch((error: unknown) => error as HttpErrorResponse);
    expect(failure).toBeInstanceOf(HttpErrorResponse);
    expect((failure as HttpErrorResponse).status).toBe(401);
    expect((failure as HttpErrorResponse).error.message).toContain('Invalid login');
  });

  it('answers an operation nobody serves yet with 501 and its name', async () => {
    const failure = await TestBed.inject(BucketService)
      .getBucketRewind({ bucket_name: 'x', date: '2026-01-01' })
      .catch((error: unknown) => error as HttpErrorResponse);
    expect((failure as HttpErrorResponse).status).toBe(501);
    expect((failure as HttpErrorResponse).error.message).toBe('GetBucketRewind is not available in this console yet');
  });

  it('says the backend cannot be reached when the network fails', async () => {
    vi.stubGlobal('fetch', vi.fn(() => Promise.reject(new TypeError('Failed to fetch'))));
    sessionStorage.setItem('s3lite-console-classic-session', JSON.stringify({ accessKey: 'admin', secretKey: 'x' }));
    const failure = await TestBed.inject(AuthService)
      .sessionCheck()
      .catch((error: unknown) => error as HttpErrorResponse);
    expect([(failure as HttpErrorResponse).status, (failure as HttpErrorResponse).error.message]).toEqual([0, 'The backend cannot be reached.']);
  });
});

describe('the console API interceptor with its own routes', () => {
  const seen: ConsoleCall[] = [];
  const routes: Route[] = [
    {
      operation: 'Things',
      method: 'PUT',
      pattern: '/things/{name}',
      handler: (call) => {
        seen.push(call);
        return Promise.resolve({ name: call.params['name'] });
      },
    },
    { operation: 'Text', method: 'GET', pattern: '/text', handler: () => Promise.resolve('plain text') },
    { operation: 'Nothing', method: 'GET', pattern: '/nothing', handler: () => Promise.resolve(undefined) },
  ];

  beforeEach(() => {
    seen.length = 0;
    setup(routes);
  });

  it('hands the handler the decoded variables, the repeated query values and the body', async () => {
    const http = TestBed.inject(HttpClient);
    const reply = await firstValueFrom(
      http.put(`${ROOT}/things/a%20b?x=1&x=2`, { n: 1 }, { params: { y: ['3', '4'] } }),
    );
    expect(reply).toEqual({ name: 'a b' });
    expect(seen[0]).toEqual({ params: { name: 'a b' }, query: { x: ['1', '2'], y: ['3', '4'] }, body: { n: 1 } });
  });

  it('gives the reply in the form the client asked for', async () => {
    const http = TestBed.inject(HttpClient);
    expect(await firstValueFrom(http.get(`${ROOT}/text`, { responseType: 'text' }))).toBe('plain text');
    expect(await firstValueFrom(http.get(`${ROOT}/nothing`))).toBeNull();
    expect(await (await firstValueFrom(http.get(`${ROOT}/text`, { responseType: 'blob' }))).text()).toBe('plain text');
  });

  it('answers 404 for a path below the root that is no operation', async () => {
    const failure = await firstValueFrom(TestBed.inject(HttpClient).get(`${ROOT}/unknown`)).catch((error: unknown) => error as HttpErrorResponse);
    expect((failure as HttpErrorResponse).status).toBe(404);
  });

  it('lets a request outside the root go on untouched', async () => {
    const http = TestBed.inject(HttpClient);
    const pending = firstValueFrom(http.get('/somewhere/else'));
    const controller = TestBed.inject(HttpTestingController);
    controller.expectOne('/somewhere/else').flush({ ok: true });
    expect(await pending).toEqual({ ok: true });
    controller.expectNone(`${ROOT}/anything`);
  });
});
