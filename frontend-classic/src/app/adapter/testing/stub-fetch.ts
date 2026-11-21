// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Provider } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { vi } from 'vitest';
import { CredentialStore } from '../signing/credential-store';

/** An answer of the server as the recording script stores it: `{"status":..,"body":".."}`. */
export interface RecordedReply {
  status: number;
  body: string;
}

/** One call the code under test sent with `fetch`. */
export interface FetchCall {
  method: string;
  /** Path and query, without the origin. */
  target: string;
  headers: Record<string, string>;
  body: unknown;
}

export type FetchAnswer = RecordedReply | Response;

/** Replaces `fetch` by a function that answers with the given replies and keeps what it was asked. */
export class FetchStub {
  readonly calls: FetchCall[] = [];

  /** `answer` gets each call and returns the reply; a list of replies is given out in turn. */
  constructor(private readonly answer: ((call: FetchCall) => FetchAnswer) | readonly FetchAnswer[]) {
    vi.stubGlobal('fetch', (url: URL | string, init: RequestInit = {}) => {
      const parsed = new URL(String(url));
      const call: FetchCall = { method: init.method ?? 'GET', target: parsed.pathname + parsed.search, headers: (init.headers ?? {}) as Record<string, string>, body: init.body };
      this.calls.push(call);
      const reply = typeof this.answer === 'function' ? this.answer(call) : this.answer[Math.min(this.calls.length, this.answer.length) - 1];
      return Promise.resolve(reply instanceof Response ? reply : new Response(reply.status === 204 ? null : reply.body, { status: reply.status }));
    });
  }
}

/** A signed-in session on `http://localhost:9000` in a fresh test module that has the given providers. */
export function signInForTest(providers: Provider[] = []): void {
  sessionStorage.clear();
  TestBed.resetTestingModule();
  TestBed.configureTestingModule({ providers });
  TestBed.inject(CredentialStore).signIn({ accessKey: 'AK', secretKey: 'SK', endpoint: 'http://localhost:9000', region: 'us-east-1' });
}
