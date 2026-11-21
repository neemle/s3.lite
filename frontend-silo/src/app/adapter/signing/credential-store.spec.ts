// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CredentialStore, DEFAULT_REGION, STORAGE_KEY } from './credential-store';

const SESSION = { accessKey: 'AK', secretKey: 'SK', endpoint: 'http://server:9000', region: 'eu-west-1' };

function fresh(): CredentialStore {
  TestBed.resetTestingModule();
  return TestBed.inject(CredentialStore);
}

describe('CredentialStore', () => {
  beforeEach(() => sessionStorage.clear());
  afterEach(() => vi.restoreAllMocks());

  it('starts signed out and knows the origin of the page', () => {
    const store = fresh();
    expect([store.signedIn(), store.accessKey(), store.origin()]).toEqual([false, '', window.location.origin]);
  });

  it('keeps the session in the session storage of the tab, under a key of its own', () => {
    fresh().signIn(SESSION);
    expect(sessionStorage.getItem(STORAGE_KEY)).toContain('"accessKey":"AK"');
    expect(sessionStorage.getItem('s3lite-console-session')).toBeNull();
    const reloaded = fresh();
    expect([reloaded.signedIn(), reloaded.accessKey(), reloaded.origin()]).toEqual([true, 'AK', 'http://server:9000']);
  });

  it('fills in the region and the endpoint of an old session', () => {
    sessionStorage.setItem(STORAGE_KEY, JSON.stringify({ accessKey: 'AK', secretKey: 'SK' }));
    const store = fresh();
    expect(store.session()).toEqual({ accessKey: 'AK', secretKey: 'SK', endpoint: '', region: DEFAULT_REGION });
  });

  it('forgets everything on sign out', () => {
    const store = fresh();
    store.signIn(SESSION);
    store.signOut();
    expect([store.signedIn(), sessionStorage.getItem(STORAGE_KEY)]).toEqual([false, null]);
  });

  it('ignores a stored value it cannot read or that has no keys', () => {
    sessionStorage.setItem(STORAGE_KEY, '{broken');
    expect(fresh().signedIn()).toBe(false);
    sessionStorage.setItem(STORAGE_KEY, '{"accessKey":"AK"}');
    expect(fresh().signedIn()).toBe(false);
  });

  it('works for the life of the page when the storage is blocked', () => {
    const store = fresh();
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'removeItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    store.signIn(SESSION);
    expect(store.signedIn()).toBe(true);
    store.signOut();
    expect(store.signedIn()).toBe(false);
  });
});
