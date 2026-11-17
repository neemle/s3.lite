import { LdapEntities } from '../../../api/models/ldap-entities';
import { LdapEntitiesRequest } from '../../../api/models/ldap-entities-request';

export type LdapEntityKind = 'Group' | 'User' | 'Policy';

export interface LdapResultSection {
  readonly title: 'Policies' | 'Groups' | 'Users';
  readonly items: readonly string[];
}

export interface LdapResultEntry {
  readonly name: string;
  readonly sections: readonly LdapResultSection[];
}

function clean(values: readonly string[]): string[] {
  return values.map((value) => value.trim()).filter((value) => value !== '');
}

/** Only the non-empty filters are sent; the server queries what it receives. */
export function toEntitiesRequest(
  users: readonly string[],
  groups: readonly string[],
  policies: readonly string[],
): LdapEntitiesRequest {
  const filters = {
    users: clean(users),
    groups: clean(groups),
    policies: clean(policies),
  };
  return {
    ...(filters.users.length > 0 && { users: filters.users }),
    ...(filters.groups.length > 0 && { groups: filters.groups }),
    ...(filters.policies.length > 0 && { policies: filters.policies }),
  };
}

function section(
  title: LdapResultSection['title'],
  items: readonly string[] | undefined,
): LdapResultSection[] {
  return items ? [{ title, items }] : [];
}

/** Flattens one entity family of a lookup result into display entries. */
export function resultEntries(
  kind: LdapEntityKind,
  results: LdapEntities,
): LdapResultEntry[] {
  switch (kind) {
    case 'Group':
      return (results.groups ?? []).map((group) => ({
        name: group.group ?? '',
        sections: section('Policies', group.policies),
      }));
    case 'User':
      return (results.users ?? []).map((user) => ({
        name: user.user ?? '',
        sections: section('Policies', user.policies),
      }));
    case 'Policy':
      return (results.policies ?? []).map((policy) => ({
        name: policy.policy ?? '',
        sections: [
          ...section('Groups', policy.groups),
          ...section('Users', policy.users),
        ],
      }));
  }
}

export function hasAnyResult(results: LdapEntities): boolean {
  return !!results.groups || !!results.users || !!results.policies;
}
