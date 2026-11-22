// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import reset from '../fixtures/events/config-reset.json';
import resetMissing from '../fixtures/events/config-reset-missing.json';
import set from '../fixtures/events/config-set.json';
import setUnknown from '../fixtures/events/config-set-unknown.json';
import { FetchStub, signInForTest } from '../testing/stub-fetch';
import { ConfigApi } from './config-api';
import { ConfigText } from './config-text';

describe('ConfigText', () => {
  it('writes a target and its keys, with a value that has a blank in quotes', () => {
    expect(ConfigText.line('notify_webhook:1', [{ key: 'endpoint', value: 'http://h/' }, { key: 'comment', value: 'a note\twith blanks' }])).toBe('notify_webhook:1 endpoint=http://h/ comment="a note\twith blanks"');
  });

  it('writes a target without keys as the name alone', () => {
    expect(ConfigText.line('api', [])).toBe('api');
  });
});

describe('ConfigApi', () => {
  let api: ConfigApi;

  beforeEach(() => {
    signInForTest();
    api = TestBed.inject(ConfigApi);
  });

  afterEach(() => vi.unstubAllGlobals());

  it('sets keys with the line as plain text (recorded answer)', async () => {
    const stub = new FetchStub([set]);
    expect(await api.set('notify_webhook:fx-second endpoint=http://h/')).toEqual({ restart: true });
    expect(stub.calls[0]).toMatchObject({ method: 'PUT', target: '/api/v1/config/kv', body: 'notify_webhook:fx-second endpoint=http://h/' });
    expect(stub.calls[0].headers['content-type']).toBe('text/plain');
  });

  it('resets a target with its name as the body', async () => {
    const stub = new FetchStub([reset]);
    expect(await api.reset('notify_webhook:fx-second')).toEqual({ restart: true });
    expect(stub.calls[0]).toMatchObject({ method: 'DELETE', target: '/api/v1/config/kv', body: 'notify_webhook:fx-second' });
  });

  it('says why the server refused (recorded answers)', async () => {
    new FetchStub([setUnknown, resetMissing]);
    await expect(api.set('notify_webhook:fx-bad nosuchkey=1')).rejects.toMatchObject({ status: 400 });
    await expect(api.reset('notify_webhook:fx-missing')).rejects.toMatchObject({ status: 404, message: expect.stringContaining('does not exist') });
  });
});
