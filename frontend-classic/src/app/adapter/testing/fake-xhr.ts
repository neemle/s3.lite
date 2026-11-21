// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { vi } from 'vitest';

/** What the fake server answers to one request: a status, a body and headers. */
export interface XhrAnswer {
  status: number;
  text?: string;
  headers?: Record<string, string>;
  /** Bytes reported as sent before the answer. */
  progress?: number[];
}

/** A stand-in for `XMLHttpRequest` that records the request and answers from a script. */
export class FakeXhr {
  static instances: FakeXhr[] = [];
  /** Gives the answer for a request; `undefined` leaves it hanging (the test answers or cancels it). */
  static script: (request: FakeXhr) => XhrAnswer | undefined = () => ({ status: 200 });

  method = '';
  url = '';
  headers: Record<string, string> = {};
  body: unknown;
  aborted = false;
  status = 0;
  responseText = '';
  upload: { onprogress: ((event: { loaded: number }) => void) | null } = { onprogress: null };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  private answerHeaders: Record<string, string> = {};

  /** Installs the fake as the global `XMLHttpRequest`. */
  static install(script: (request: FakeXhr) => XhrAnswer | undefined = () => ({ status: 200 })): void {
    FakeXhr.instances = [];
    FakeXhr.script = script;
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
  }

  open(method: string, url: string): void {
    this.method = method;
    this.url = url;
  }

  setRequestHeader(name: string, value: string): void {
    this.headers[name] = value;
  }

  send(body: unknown): void {
    this.body = body;
    FakeXhr.instances.push(this);
    const answer = FakeXhr.script(this);
    if (answer) {
      setTimeout(() => this.answer(answer));
    }
  }

  getResponseHeader(name: string): string | null {
    return this.answerHeaders[name.toLowerCase()] ?? null;
  }

  abort(): void {
    this.aborted = true;
  }

  /** Reports progress, then answers: what the server does when it has the body. */
  answer(answer: XhrAnswer): void {
    for (const loaded of answer.progress ?? []) {
      this.upload.onprogress?.({ loaded });
    }
    this.status = answer.status;
    this.responseText = answer.text ?? '';
    this.answerHeaders = Object.fromEntries(Object.entries(answer.headers ?? {}).map(([name, value]) => [name.toLowerCase(), value]));
    this.onload?.();
  }

  /** The network fails. */
  fail(): void {
    this.onerror?.();
  }
}
