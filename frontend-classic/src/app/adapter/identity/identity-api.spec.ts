// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import groups from '../fixtures/identity/groups.json';
import saCreateCustom from '../fixtures/identity/sa-create-custom.json';
import saList from '../fixtures/identity/sa-list-alice.json';
import users from '../fixtures/identity/users.json';
import { SignedHttp } from '../signing/signed-http';
import { bodyOf } from '../testing/fake-identity-api';
import { IdentityApi } from './identity-api';

describe('IdentityApi', () => {
  const json = vi.fn();
  let api: IdentityApi;

  beforeEach(() => {
    json.mockReset();
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({ providers: [{ provide: SignedHttp, useValue: { json } }] });
    api = TestBed.inject(IdentityApi);
  });

  it('lists users, or the users with access to a bucket, and takes null for none', async () => {
    json.mockResolvedValueOnce(bodyOf(users));
    expect(Object.keys(await api.users())).toEqual(['alice', 'bob', 'carol']);
    expect(json).toHaveBeenLastCalledWith('GET', '/api/v1/users', { query: { bucket: undefined } });
    json.mockResolvedValueOnce(null);
    expect(await api.users('photos')).toEqual({});
    expect(json).toHaveBeenLastCalledWith('GET', '/api/v1/users', { query: { bucket: 'photos' } });
  });

  it('reads, makes, disables and deletes a user (names are encoded)', async () => {
    json.mockResolvedValue({ status: 'enabled' });
    expect(await api.user('a b')).toEqual({ status: 'enabled' });
    expect(json).toHaveBeenLastCalledWith('GET', '/api/v1/users/a%20b');
    await api.putUser('alice', 'secret', 'enabled');
    expect(json).toHaveBeenLastCalledWith('PUT', '/api/v1/users/alice', { body: { secretKey: 'secret', status: 'enabled' } });
    await api.setUserStatus('alice', 'disabled');
    expect(json).toHaveBeenLastCalledWith('PUT', '/api/v1/users/alice/status', { query: { status: 'disabled' } });
    await api.removeUser('alice');
    expect(json).toHaveBeenLastCalledWith('DELETE', '/api/v1/users/alice');
  });

  it('lists groups and reads one, takes null for none', async () => {
    json.mockResolvedValueOnce(bodyOf(groups));
    expect(await api.groups()).toEqual(['devs', 'idle', 'ops', 'staff']);
    json.mockResolvedValueOnce(null);
    expect(await api.groups()).toEqual([]);
    json.mockResolvedValueOnce({ name: 'devs' });
    expect(await api.group('devs')).toEqual({ name: 'devs' });
    expect(json).toHaveBeenLastCalledWith('GET', '/api/v1/groups/devs');
  });

  it('changes the members and the status of a group', async () => {
    await api.changeMembers('devs', ['alice'], true);
    expect(json).toHaveBeenLastCalledWith('PUT', '/api/v1/groups/devs/members', { body: { members: ['alice'], isRemove: true } });
    await api.setGroupStatus('devs', 'disabled');
    expect(json).toHaveBeenLastCalledWith('PUT', '/api/v1/groups/devs/status', { query: { status: 'disabled' } });
  });

  it('lists, reads, makes and deletes policies', async () => {
    json.mockResolvedValueOnce({ readonly: {} });
    expect(await api.policies('photos')).toEqual({ readonly: {} });
    expect(json).toHaveBeenLastCalledWith('GET', '/api/v1/policies', { query: { bucket: 'photos' } });
    json.mockResolvedValueOnce(null);
    expect(await api.policies()).toEqual({});
    json.mockResolvedValueOnce({ Version: '2012-10-17' });
    expect(await api.policy('readonly')).toEqual({ Version: '2012-10-17' });
    expect(json).toHaveBeenLastCalledWith('GET', '/api/v1/policies/readonly');
    await api.putPolicy('mine', { Version: '2012-10-17' });
    expect(json).toHaveBeenLastCalledWith('PUT', '/api/v1/policies/mine', { body: { Version: '2012-10-17' } });
    await api.removePolicy('mine');
    expect(json).toHaveBeenLastCalledWith('DELETE', '/api/v1/policies/mine');
  });

  it('sets the policies of a user or a group in one call, as a comma separated list', async () => {
    await api.setPolicies('alice', false, ['readwrite', 'fx-photos']);
    expect(json).toHaveBeenLastCalledWith('PUT', '/api/v1/policy-mappings', { query: { policyName: 'readwrite,fx-photos', userOrGroup: 'alice', isGroup: false } });
    await api.setPolicies('devs', true, []);
    expect(json).toHaveBeenLastCalledWith('PUT', '/api/v1/policy-mappings', { query: { policyName: '', userOrGroup: 'devs', isGroup: true } });
    json.mockResolvedValueOnce({ policyMappings: [] });
    expect(await api.policyEntities({ policy: 'readonly' })).toEqual({ policyMappings: [] });
    expect(json).toHaveBeenLastCalledWith('GET', '/api/v1/policy-mappings', { query: { policy: 'readonly' } });
  });

  it('lists service accounts of a user or of the caller, and takes null for none', async () => {
    json.mockResolvedValueOnce(bodyOf(saList));
    expect((await api.serviceAccounts('alice')).map((entry) => entry.accessKey)).toEqual(['fxkeyalice0002', 'fxkeyalice0001']);
    expect(json).toHaveBeenLastCalledWith('GET', '/api/v1/service-accounts', { query: { user: 'alice' } });
    json.mockResolvedValueOnce({ accounts: null });
    expect(await api.serviceAccounts()).toEqual([]);
    json.mockResolvedValueOnce(undefined);
    expect(await api.serviceAccounts()).toEqual([]);
  });

  it('reads, makes, changes and deletes a service account', async () => {
    json.mockResolvedValueOnce({ name: 'backup' });
    expect(await api.serviceAccount('key 1')).toEqual({ name: 'backup' });
    expect(json).toHaveBeenLastCalledWith('GET', '/api/v1/service-accounts/key%201');
    json.mockResolvedValueOnce(bodyOf(saCreateCustom));
    expect(await api.addServiceAccount({ targetUser: 'alice' })).toMatchObject({ accessKey: 'fxkeyalice0001' });
    expect(json).toHaveBeenLastCalledWith('PUT', '/api/v1/service-accounts', { body: { targetUser: 'alice' } });
    await api.changeServiceAccount('key1', { newStatus: 'off' });
    expect(json).toHaveBeenLastCalledWith('POST', '/api/v1/service-accounts/key1', { body: { newStatus: 'off' } });
    await api.removeServiceAccount('key1');
    expect(json).toHaveBeenLastCalledWith('DELETE', '/api/v1/service-accounts/key1');
  });
});
