// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { IdentityApi } from './identity-api';
import { splitNames } from './reshape';

interface PolicyDocument {
  Version?: string;
  Statement?: unknown;
}

function statementsOf(document: unknown): unknown[] {
  const statement = (document as PolicyDocument | undefined)?.Statement;
  if (Array.isArray(statement)) {
    return statement;
  }
  return statement ? [statement] : [];
}

/** What a user may do through the policies of the user and of its groups, as one policy document. */
@Injectable({ providedIn: 'root' })
export class EffectivePolicy {
  private readonly api = inject(IdentityApi);

  /** The policy document that adds up the policies of the user and of the groups it belongs to. */
  async ofUser(user: string): Promise<string> {
    const record = await this.api.user(user);
    const names = new Set(splitNames(record.policyName));
    for (const group of record.memberOf ?? []) {
      const info = await this.api.group(group);
      // A disabled group gives its members nothing.
      if (info.status !== 'disabled') {
        splitNames(info.policy).forEach((name) => names.add(name));
      }
    }
    const documents = await this.api.policies();
    const statements = [...names].flatMap((name) => statementsOf(documents[name]));
    return JSON.stringify({ Version: '2012-10-17', Statement: statements });
  }
}
