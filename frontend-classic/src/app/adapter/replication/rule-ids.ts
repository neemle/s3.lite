// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable } from '@angular/core';

const ID_LENGTH = 20;

/** Makes the ids of replication rules: twenty characters of base 32, as the tools of S3 make them. */
@Injectable({ providedIn: 'root' })
export class RuleIds {
  next(): string {
    const bytes = crypto.getRandomValues(new Uint8Array(ID_LENGTH));
    return Array.from(bytes, (byte) => (byte % 32).toString(32)).join('');
  }
}
