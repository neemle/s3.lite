// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { ApiError, describeError } from '../signing/signed-http';

/** What the browser needs to send one signed PUT. */
export interface PutRequest {
  url: URL;
  /** The signed headers (`prepare` of `SignedHttp`). */
  headers: Record<string, string>;
  body: Blob;
}

/** One signed PUT sent with `XMLHttpRequest`: `fetch` cannot report how much of a body went out. */
export class XhrPut {
  constructor(
    private readonly request: PutRequest,
    private readonly signal: AbortSignal,
  ) {}

  /** Sends the body; `onProgress` gets the number of bytes sent so far. Resolves with the ETag the server answers. */
  send(onProgress: (sent: number) => void): Promise<string> {
    return new Promise((resolve, reject) => {
      if (this.signal.aborted) {
        reject(new ApiError(0, 'The upload was cancelled'));
        return;
      }
      const transfer = new XMLHttpRequest();
      transfer.open('PUT', this.request.url.toString());
      for (const [name, value] of Object.entries(this.request.headers)) {
        transfer.setRequestHeader(name, value);
      }
      transfer.upload.onprogress = (event) => onProgress(event.loaded);
      transfer.onload = () => {
        if (transfer.status >= 200 && transfer.status < 300) {
          resolve(transfer.getResponseHeader('ETag') ?? '');
        } else {
          reject(describeError(transfer.status, transfer.responseText));
        }
      };
      transfer.onerror = () => reject(new ApiError(0, 'The connection to the server failed'));
      this.signal.addEventListener(
        'abort',
        () => {
          transfer.abort();
          reject(new ApiError(0, 'The upload was cancelled'));
        },
        { once: true },
      );
      transfer.send(this.request.body);
    });
  }
}
