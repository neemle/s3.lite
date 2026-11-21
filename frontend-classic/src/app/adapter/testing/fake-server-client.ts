// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Provider } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { Mock, vi } from 'vitest';
import { AccountInfo, AdminApi } from '../admin-api';
import { ConsoleCall } from '../console-call';
import { ServerClient } from '../server-client';

export interface FakeAdmin {
  account: Mock<() => Promise<AccountInfo>>;
  setBucketQuota: Mock<(bucket: string, bytes: number) => Promise<void>>;
  bucketQuota: Mock<(bucket: string) => Promise<number>>;
  probe: Mock<(path: string) => Promise<unknown>>;
}

/**
 * A `ServerClient` whose admin API is a fake: tests give the replies (recorded fixtures) per path. `overrides` replace other
 * services of the client (the S3 APIs and the helpers of the object browser) with fakes.
 */
export function fakeServerClient(probes: Record<string, unknown> = {}, overrides: Provider[] = []): { client: ServerClient; admin: FakeAdmin } {
  const admin: FakeAdmin = {
    account: vi.fn<() => Promise<AccountInfo>>(),
    setBucketQuota: vi.fn(() => Promise.resolve()),
    bucketQuota: vi.fn(() => Promise.resolve(0)),
    probe: vi.fn((path: string) => Promise.resolve(probes[path] ?? null)),
  };
  TestBed.resetTestingModule();
  TestBed.configureTestingModule({ providers: [{ provide: AdminApi, useValue: admin }, ...overrides] });
  sessionStorage.clear();
  return { client: TestBed.inject(ServerClient), admin };
}

export function callOf(parts: Partial<ConsoleCall> = {}): ConsoleCall {
  return { params: {}, query: {}, body: null, ...parts };
}
