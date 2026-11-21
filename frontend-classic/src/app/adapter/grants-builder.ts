// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable } from '@angular/core';
import { CONSOLE_UI_RESOURCE, SCOPES } from '../core/permissions/scopes';
import { Grants } from '../core/permissions/grants';
import { PolicyDocument } from './admin-api';

/** The actions the screens ask for: a wildcard action of a policy is expanded to the ones of these it covers. */
const KNOWN_ACTIONS: readonly string[] = Object.values(SCOPES);

function listOf(value: string | string[] | undefined): string[] {
  if (value === undefined) {
    return [];
  }
  return Array.isArray(value) ? value : [value];
}

function matcherOf(action: string): RegExp {
  const pattern = action.replace(/[.+^${}()|[\]\\]/g, String.raw`\$&`).replaceAll('*', '.*').replaceAll('?', '.');
  return new RegExp(`^${pattern}$`, 'i');
}

/**
 * Turns the effective policy of a user into the permission map of the console session: resource (an ARN) to the actions
 * allowed on it, and the `console-ui` key with every action the user is allowed on anything. Only `Allow` statements count:
 * a `Deny` is enforced by the server on each call anyway.
 */
@Injectable({ providedIn: 'root' })
export class GrantsBuilder {
  build(policy: PolicyDocument | null | undefined): Grants {
    return this.collect(this.allowed(policy));
  }

  private allowed(policy: PolicyDocument | null | undefined): { actions: string[]; resources: string[] }[] {
    const raw = policy?.Statement;
    const statements = Array.isArray(raw) ? raw : raw ? [raw] : [];
    return statements
      .filter((statement) => statement.Effect === 'Allow')
      .map((statement) => ({ actions: this.expand(listOf(statement.Action)), resources: listOf(statement.Resource) }));
  }

  private expand(actions: readonly string[]): string[] {
    const expanded = new Set(actions);
    for (const action of actions.filter((candidate) => /[*?]/.test(candidate))) {
      const matches = matcherOf(action);
      KNOWN_ACTIONS.filter((known) => matches.test(known)).forEach((known) => expanded.add(known));
    }
    return [...expanded];
  }

  private collect(statements: readonly { actions: string[]; resources: string[] }[]): Grants {
    const grants = new Map<string, Set<string>>();
    const add = (resource: string, actions: readonly string[]) => {
      const held = grants.get(resource) ?? new Set<string>();
      actions.forEach((action) => held.add(action));
      grants.set(resource, held);
    };
    for (const statement of statements) {
      statement.resources.forEach((resource) => add(resource, statement.actions));
      add(CONSOLE_UI_RESOURCE, statement.actions);
    }
    return Object.fromEntries([...grants].map(([resource, actions]) => [resource, [...actions]]));
  }
}
