// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Provider } from '@angular/core';
import { vi } from 'vitest';
import { IdentityApi } from '../identity/identity-api';
import { RecordedReply } from './stub-fetch';

/** The body of a recorded answer, read as JSON. */
export function bodyOf<T>(reply: RecordedReply): T {
  return JSON.parse(reply.body) as T;
}

/** The identity API with every call a mock; a test gives the answers (recorded fixtures) it needs. */
export class FakeIdentityApi {
  users = vi.fn();
  user = vi.fn();
  putUser = vi.fn().mockResolvedValue(undefined);
  removeUser = vi.fn().mockResolvedValue(undefined);
  setUserStatus = vi.fn().mockResolvedValue(undefined);
  groups = vi.fn();
  group = vi.fn();
  changeMembers = vi.fn().mockResolvedValue(undefined);
  setGroupStatus = vi.fn().mockResolvedValue(undefined);
  policies = vi.fn();
  policy = vi.fn();
  putPolicy = vi.fn().mockResolvedValue(undefined);
  removePolicy = vi.fn().mockResolvedValue(undefined);
  setPolicies = vi.fn().mockResolvedValue(undefined);
  policyEntities = vi.fn();
  serviceAccounts = vi.fn();
  serviceAccount = vi.fn();
  addServiceAccount = vi.fn();
  changeServiceAccount = vi.fn().mockResolvedValue(undefined);
  removeServiceAccount = vi.fn().mockResolvedValue(undefined);

  /** The provider that puts this fake in place of the real API. */
  provider(): Provider {
    return { provide: IdentityApi, useValue: this };
  }
}
