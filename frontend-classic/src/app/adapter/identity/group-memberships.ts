// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { IdentityApi } from './identity-api';

/** What has to change to turn the current list of names into the wanted one. */
export interface NameChanges {
  added: string[];
  removed: string[];
}

/** The names the wanted list has and the current one has not (added), and the other way round (removed). */
export function nameChanges(current: readonly string[], wanted: readonly string[]): NameChanges {
  const wantedSet = new Set(wanted);
  const currentSet = new Set(current);
  return { added: [...wantedSet].filter((name) => !currentSet.has(name)), removed: current.filter((name) => !wantedSet.has(name)) };
}

/** Who is in which group: the server only adds or removes members of one group at a time, the console sets whole lists. */
@Injectable({ providedIn: 'root' })
export class GroupMemberships {
  private readonly api = inject(IdentityApi);

  /** Puts the user in exactly these groups. */
  async setGroupsOfUser(user: string, wanted: readonly string[]): Promise<void> {
    const current = (await this.api.user(user)).memberOf ?? [];
    const { added, removed } = nameChanges(current, wanted);
    for (const group of added) {
      await this.api.changeMembers(group, [user], false);
    }
    for (const group of removed) {
      await this.api.changeMembers(group, [user], true);
    }
  }

  /** Makes exactly these users the members of the group. */
  async setMembersOfGroup(group: string, wanted: readonly string[]): Promise<void> {
    const current = (await this.api.group(group)).members ?? [];
    const { added, removed } = nameChanges(current, wanted);
    if (added.length > 0) {
      await this.api.changeMembers(group, added, false);
    }
    if (removed.length > 0) {
      await this.api.changeMembers(group, removed, true);
    }
  }

  /** Deletes the group. The server deletes only an empty group, so its members are taken out first. */
  async removeGroup(group: string): Promise<void> {
    const members = (await this.api.group(group)).members ?? [];
    if (members.length > 0) {
      await this.api.changeMembers(group, members, true);
    }
    await this.api.changeMembers(group, [], true);
  }
}
