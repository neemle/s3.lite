// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { AddGroupRequest } from '../../api/models/add-group-request';
import { Group } from '../../api/models/group';
import { ListGroupsResponse } from '../../api/models/list-groups-response';
import { UpdateGroupRequest } from '../../api/models/update-group-request';
import { Handler, Route } from '../console-call';
import { groupOf } from '../identity/reshape';
import { ServerClient } from '../server-client';

/** The group as the console shows it, read from the server after a change. */
async function readGroup(client: ServerClient, name: string): Promise<Group> {
  return groupOf(name, await client.identity.group(name));
}

const listGroups: Handler = async (_call, client): Promise<ListGroupsResponse> => {
  const groups = await client.identity.groups();
  return { groups, total: groups.length };
};

const groupInfo: Handler = (call, client): Promise<Group> => readGroup(client, call.params['name']);

/** A group exists as soon as it has a member list, even an empty one. */
const addGroup: Handler = async (call, client): Promise<undefined> => {
  const { group, members } = call.body as AddGroupRequest;
  await client.identity.changeMembers(group, members ?? [], false);
  return undefined;
};

const updateGroup: Handler = async (call, client): Promise<Group> => {
  const name = call.params['name'];
  const { members, status } = call.body as UpdateGroupRequest;
  await client.memberships.setMembersOfGroup(name, members ?? []);
  if (status !== (await client.identity.group(name)).status) {
    await client.identity.setGroupStatus(name, status);
  }
  return readGroup(client, name);
};

const removeGroup: Handler = async (call, client): Promise<undefined> => {
  await client.memberships.removeGroup(call.params['name']);
  return undefined;
};

/** The operations of the "group" tag of the console API. */
export const groupRoutes: readonly Route[] = [
  { operation: 'RemoveGroup', method: 'DELETE', pattern: '/group/{name}', handler: removeGroup },
  { operation: 'GroupInfo', method: 'GET', pattern: '/group/{name}', handler: groupInfo },
  { operation: 'UpdateGroup', method: 'PUT', pattern: '/group/{name}', handler: updateGroup },
  { operation: 'ListGroups', method: 'GET', pattern: '/groups', handler: listGroups },
  { operation: 'AddGroup', method: 'POST', pattern: '/groups', handler: addGroup },
];
