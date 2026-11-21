import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { AdminService } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n } from '../core/i18n';
import { S3Service } from '../core/s3.service';
import { SessionService } from '../core/session.service';
import { GroupsPage } from './groups-page';
import { KeysPage, expiryFor } from './keys-page';
import { OverviewPage } from './overview-page';
import { PoliciesPage } from './policies-page';
import { UsersPage, userNameProblem } from './users-page';
import { DrivesPage, movedPercent, poolState } from './drives-page';
import { TiersPage, kindOf, placeOf, tierNameProblem } from './tiers-page';
import { generateSecret } from './secret';
import { driveFill, driveHealth, groupDrives, sizeDistribution } from './usage';

type Fixture = { nativeElement: HTMLElement; detectChanges(): void; whenStable(): Promise<unknown> };

async function settle(fixture: Fixture): Promise<void> {
  await fixture.whenStable();
  await new Promise((resolve) => setTimeout(resolve));
  fixture.detectChanges();
  await fixture.whenStable();
  await new Promise((resolve) => setTimeout(resolve));
  fixture.detectChanges();
}

function provide(admin: Record<string, unknown>, s3: Record<string, unknown> = {}): void {
  sessionStorage.clear();
  localStorage.clear();
  TestBed.resetTestingModule();
  TestBed.configureTestingModule({ providers: [provideRouter([]), { provide: AdminService, useValue: admin }, { provide: S3Service, useValue: s3 }] });
  TestBed.inject(I18n).prefer('en');
}

async function type(fixture: Fixture, selector: string, value: string): Promise<void> {
  const input = fixture.nativeElement.querySelector(selector) as HTMLInputElement | HTMLTextAreaElement;
  input.value = value;
  input.dispatchEvent(new Event('input'));
  await settle(fixture);
}

function click(root: HTMLElement, label: string): void {
  const found = [...root.querySelectorAll('button')].find((candidate) => candidate.textContent?.trim() === label);
  if (!found) {
    throw new Error(`no button ${label}`);
  }
  found.click();
}

const text = (fixture: Fixture) => fixture.nativeElement.textContent ?? '';

afterEach(() => vi.unstubAllGlobals());

describe('usage helpers', () => {
  const drive = (state: string, total: number, avail: number) => ({ endpoint: '/d', state, totalspace: total, usedspace: total - avail, availspace: avail });

  it('measures how full a drive is and how it is doing', () => {
    expect(driveFill(drive('ok', 1000, 250))).toBe(75);
    expect(driveFill(drive('ok', 0, 0))).toBe(0);
    expect(driveHealth(drive('ok', 1000, 500))).toBe('ok');
    expect(driveHealth(drive('ok', 1000, 50))).toBe('warn');
    expect(driveHealth(drive('offline', 0, 0))).toBe('bad');
  });

  it('groups the drives by pool and set, in order', () => {
    const groups = groupDrives([
      { endpoint: 'n1', drives: [{ ...drive('ok', 1, 1), pool_index: 1, set_index: 0, disk_index: 1 }, { ...drive('ok', 1, 1), pool_index: 0, set_index: 0, disk_index: 0 }] },
      { endpoint: 'n2', drives: [{ ...drive('ok', 1, 1), pool_index: 1, set_index: 0, disk_index: 0 }] },
    ]);
    expect(groups.map((group) => [group.pool, group.set, group.drives.length])).toEqual([[0, 0, 1], [1, 0, 2]]);
    expect(groups[1].drives.map((entry) => entry.server)).toEqual(['n2', 'n1']);
  });

  it('adds up the sizes of the objects over the buckets, smallest range first', () => {
    const usage = {
      lastUpdate: '', objectsCount: 0, versionsCount: 0, deleteMarkersCount: 0, objectsTotalSize: 0, bucketsCount: 2,
      bucketsUsageInfo: {
        a: { size: 0, objectsCount: 0, objectsSizesHistogram: { LESS_THAN_1024_B: 2, BETWEEN_1_MB_AND_10_MB: 1 } },
        b: { size: 0, objectsCount: 0, objectsSizesHistogram: { LESS_THAN_1024_B: 3 } },
      },
    };
    const distribution = sizeDistribution(usage);
    expect(distribution[0]).toEqual({ label: 'size.lt1k', value: 5 });
    expect(distribution.find((entry) => entry.label === 'size.1m10m')?.value).toBe(1);
    expect(sizeDistribution(null).every((entry) => entry.value === 0)).toBe(true);
  });
});

describe('secrets and names', () => {
  it('generates a different password of letters and digits each time', () => {
    const one = generateSecret();
    expect(one).toMatch(/^[A-Za-z0-9]{24}$/);
    expect(generateSecret()).not.toBe(one);
  });

  it('checks the name of a user', () => {
    expect(userNameProblem('alice')).toBe(false);
    expect(userNameProblem('a.b-c_d@e')).toBe(false);
    expect(userNameProblem('ab')).toBe(true);
    expect(userNameProblem('bad name')).toBe(true);
  });

  it('works out when a key ends', () => {
    const now = new Date('2026-01-01T00:00:00Z');
    expect(expiryFor(null, now)).toBeUndefined();
    expect(expiryFor(30, now)?.toISOString()).toBe('2026-01-31T00:00:00.000Z');
  });
});

describe('OverviewPage', () => {
  const info = (online: number, offline: number, mode = 'online') => ({
    mode, deploymentID: 'dep-1', buckets: { count: 1 }, objects: { count: 4 }, versions: { count: 0 }, deletemarkers: { count: 0 }, usage: { size: 87 },
    backend: { backendType: 'Erasure', onlineDisks: online, offlineDisks: offline, standardSCParity: 2, totalSets: [1], totalDrivesPerSet: [4] },
    servers: [{ state: 'online', endpoint: 'node1:9000', version: 'v1', uptime: 3700, drives: [
      { endpoint: '/d1', state: 'ok', totalspace: 1000, usedspace: 100, availspace: 900, pool_index: 0, set_index: 0, disk_index: 0 },
      { endpoint: '/d2', state: offline ? 'offline' : 'ok', totalspace: 1000, usedspace: 100, availspace: 900, pool_index: 0, set_index: 0, disk_index: 1 },
    ] }],
  });
  const usage = { lastUpdate: '2026-01-01T00:00:00Z', objectsCount: 4, versionsCount: 0, deleteMarkersCount: 0, objectsTotalSize: 87, bucketsCount: 1, bucketsSizes: { photos: 87 }, bucketsUsageInfo: { photos: { size: 87, objectsCount: 4, objectsSizesHistogram: { LESS_THAN_1024_B: 4 } } } };

  it('says that everything works, and shows the buckets and the drives', async () => {
    provide({ info: vi.fn(async () => info(2, 0)), usage: vi.fn(async () => usage) });
    const fixture = TestBed.createComponent(OverviewPage);
    fixture.detectChanges();
    await settle(fixture);
    const page = text(fixture);
    expect(page).toContain('Everything is running normally');
    expect(page).toContain('photos');
    expect(page).toContain('node1:9000');
    expect(page).toContain('Pool 1');
    expect(fixture.nativeElement.querySelectorAll('app-cells .cell').length).toBe(2);
    fixture.destroy();
  });

  it('warns when a drive is down', async () => {
    provide({ info: vi.fn(async () => info(1, 1)), usage: vi.fn(async () => usage) });
    const fixture = TestBed.createComponent(OverviewPage);
    fixture.detectChanges();
    await settle(fixture);
    expect(text(fixture)).toContain('Some drives need attention');
    expect(fixture.nativeElement.querySelector('.health.warn')).not.toBeNull();
    expect(fixture.nativeElement.querySelector('app-cells .cell.bad')).not.toBeNull();
    fixture.destroy();
  });

  it('says so when the server is not online', async () => {
    provide({ info: vi.fn(async () => info(2, 0, 'initializing')), usage: vi.fn(async () => usage) });
    const fixture = TestBed.createComponent(OverviewPage);
    fixture.detectChanges();
    await settle(fixture);
    expect(fixture.nativeElement.querySelector('.health.bad')).not.toBeNull();
    fixture.destroy();
  });
});

describe('UsersPage', () => {
  function admin(extra: Record<string, unknown> = {}) {
    return {
      users: vi.fn(async () => ({ alice: { status: 'enabled', policyName: 'readwrite', memberOf: ['devs'] }, carol: { status: 'disabled' } })),
      policies: vi.fn(async () => ({ readwrite: {}, readonly: {} })),
      groups: vi.fn(async () => ['devs', 'ops']),
      addUser: vi.fn(async () => undefined),
      mapPolicy: vi.fn(async () => undefined),
      updateGroupMembers: vi.fn(async () => undefined),
      setUserStatus: vi.fn(async () => undefined),
      removeUser: vi.fn(async () => undefined),
      ...extra,
    };
  }

  it('lists the users with their permissions, groups and state', async () => {
    provide(admin());
    const fixture = TestBed.createComponent(UsersPage);
    fixture.detectChanges();
    await settle(fixture);
    const page = text(fixture);
    expect(page).toContain('alice');
    expect(page).toContain('Read and write');
    expect(page).toContain('devs');
    expect(page).toContain('Disabled');
  });

  it('adds a user with permissions and a group in one go', async () => {
    const service = admin();
    provide(service);
    const fixture = TestBed.createComponent(UsersPage);
    fixture.detectChanges();
    await settle(fixture);
    click(fixture.nativeElement, 'Add user');
    await settle(fixture);
    await type(fixture, '#user-name', 'dave');
    await type(fixture, '#user-password', 'long-enough-1');
    const boxes = [...fixture.nativeElement.querySelectorAll('app-pick-list input[type=checkbox]')] as HTMLInputElement[];
    boxes[0].checked = true;
    boxes[0].dispatchEvent(new Event('change'));
    boxes[boxes.length - 1].checked = true;
    boxes[boxes.length - 1].dispatchEvent(new Event('change'));
    await settle(fixture);
    (fixture.nativeElement.querySelector('form#user-form') as HTMLFormElement).dispatchEvent(new Event('submit'));
    await settle(fixture);
    expect(service.addUser).toHaveBeenCalledWith('dave', 'long-enough-1', true);
    expect(service.mapPolicy).toHaveBeenCalledWith('readwrite', 'dave', false);
    expect(service.updateGroupMembers).toHaveBeenCalledWith('ops', ['dave'], false);
  });

  it('does not accept a short password or a taken name', async () => {
    provide(admin());
    const fixture = TestBed.createComponent(UsersPage);
    fixture.detectChanges();
    await settle(fixture);
    click(fixture.nativeElement, 'Add user');
    await settle(fixture);
    await type(fixture, '#user-name', 'alice');
    await type(fixture, '#user-password', 'short');
    expect(text(fixture)).toContain('already exists');
    expect(text(fixture)).toContain('at least 8 characters');
    const submit = fixture.nativeElement.querySelector('button[form=user-form]') as HTMLButtonElement;
    expect(submit.disabled).toBe(true);
  });
});

describe('GroupsPage', () => {
  const admin = (extra: Record<string, unknown> = {}) => ({
    groups: vi.fn(async () => ['devs']),
    group: vi.fn(async (name: string) => ({ name, status: 'enabled', members: ['alice', 'bob', 'carol', 'dan'], policy: 'readonly' })),
    users: vi.fn(async () => ({ alice: {}, bob: {}, erin: {} })),
    policies: vi.fn(async () => ({ readonly: {} })),
    updateGroupMembers: vi.fn(async () => undefined),
    mapPolicy: vi.fn(async () => undefined),
    ...extra,
  });

  it('lists the groups with some of their members and the permissions', async () => {
    provide(admin());
    const fixture = TestBed.createComponent(GroupsPage);
    fixture.detectChanges();
    await settle(fixture);
    const page = text(fixture);
    expect(page).toContain('devs');
    expect(page).toContain('+1');
    expect(page).toContain('Read only');
  });

  it('removes the members before it deletes a group', async () => {
    const service = admin();
    provide(service);
    const fixture = TestBed.createComponent(GroupsPage);
    fixture.detectChanges();
    await settle(fixture);
    const page = fixture.componentInstance as unknown as { remove(row: unknown): Promise<void> };
    const pending = page.remove({ name: 'devs', members: ['alice', 'bob'], policies: [], status: 'enabled' });
    // The confirmation window is answered through the service the page asks.
    TestBed.inject(DialogService).settle(true);
    await pending;
    expect(service.updateGroupMembers).toHaveBeenNthCalledWith(1, 'devs', ['alice', 'bob'], true);
    expect(service.updateGroupMembers).toHaveBeenNthCalledWith(2, 'devs', [], true);
  });
});

describe('PoliciesPage', () => {
  const simple = { Version: '2012-10-17', Statement: [{ Effect: 'Allow', Action: ['s3:GetBucketLocation'], Resource: ['arn:aws:s3:::*'] }, { Effect: 'Allow', Action: ['s3:ListBucket'], Resource: ['arn:aws:s3:::*'] }, { Effect: 'Allow', Action: ['s3:GetObject'], Resource: ['arn:aws:s3:::*/*'] }] };

  it('describes the permission sets in words and tells the built in ones apart', async () => {
    provide(
      { policies: vi.fn(async () => ({ readonly: {}, viewer: simple, odd: { Version: '2012-10-17', Statement: [{ Effect: 'Deny', Action: ['s3:*'] }] } })) },
      { listBuckets: vi.fn(async () => [{ name: 'photos', created: null }]) },
    );
    const fixture = TestBed.createComponent(PoliciesPage);
    fixture.detectChanges();
    await settle(fixture);
    const page = text(fixture);
    expect(page).toContain('Built in');
    expect(page).toContain('Read only · all buckets');
    expect(page).toContain('Custom rules');
  });

  it('saves what the simple tab describes', async () => {
    const putPolicy = vi.fn(async () => undefined);
    provide({ policies: vi.fn(async () => ({})), putPolicy }, { listBuckets: vi.fn(async () => []) });
    const fixture = TestBed.createComponent(PoliciesPage);
    fixture.detectChanges();
    await settle(fixture);
    click(fixture.nativeElement, 'Add permission set');
    await settle(fixture);
    await type(fixture, '#policy-name', 'reader');
    const radios = [...fixture.nativeElement.querySelectorAll('input[name=level]')] as HTMLInputElement[];
    radios[0].dispatchEvent(new Event('change'));
    await settle(fixture);
    (fixture.nativeElement.querySelector('form#policy-form') as HTMLFormElement).dispatchEvent(new Event('submit'));
    await settle(fixture);
    expect(putPolicy).toHaveBeenCalledTimes(1);
    const [name, document] = putPolicy.mock.calls[0] as unknown as [string, { Statement: { Action: string[] }[] }];
    expect(name).toBe('reader');
    expect(document.Statement.flatMap((statement) => statement.Action)).toContain('s3:GetObject');
  });
});

describe('KeysPage', () => {
  it('lists the keys of every user once, and says when one has ended', async () => {
    const past = new Date(Date.now() - 86_400_000).toISOString();
    const serviceAccounts = vi.fn(async (user: string) => [{ accessKey: 'K1', name: 'backup', parentUser: user, accountStatus: 'on', impliedPolicy: true, expiration: past }]);
    provide({ users: vi.fn(async () => ({ alice: {} })), serviceAccounts });
    TestBed.inject(SessionService).signIn({ accessKey: 'admin', secretKey: 's', endpoint: '', region: 'us-east-1' });
    const fixture = TestBed.createComponent(KeysPage);
    fixture.detectChanges();
    await settle(fixture);
    expect(serviceAccounts).toHaveBeenCalledTimes(2);
    const page = text(fixture);
    expect(page.match(/backup/g)).toHaveLength(1);
    expect(page).toContain('Expired');
  });

  it('shows the secret of a new key once and gives an end date', async () => {
    const addServiceAccount = vi.fn(async () => ({ accessKey: 'NEWKEY', secretKey: 'SECRET' }));
    provide({ users: vi.fn(async () => ({})), serviceAccounts: vi.fn(async () => []), addServiceAccount });
    TestBed.inject(SessionService).signIn({ accessKey: 'admin', secretKey: 's', endpoint: '', region: 'us-east-1' });
    const fixture = TestBed.createComponent(KeysPage);
    fixture.detectChanges();
    await settle(fixture);
    click(fixture.nativeElement, 'Create access key');
    await settle(fixture);
    (fixture.nativeElement.querySelector('form#key-form') as HTMLFormElement).dispatchEvent(new Event('submit'));
    await settle(fixture);
    const call = addServiceAccount.mock.calls[0] as unknown as [string, string, string, Date | undefined];
    expect(call[0]).toBe('admin');
    expect(call[3]).toBeInstanceOf(Date);
    expect(text(fixture)).toContain('SECRET');
    expect(text(fixture)).toContain('shown only once');
  });
});

describe('pools', () => {
  const pool = (info?: object) => ({ id: 0, cmdline: '/data{1...4}', decommissionInfo: info as never });

  it('tells where a pool is in its retirement', () => {
    expect(poolState(pool())).toBe('active');
    expect(poolState(pool({ startTime: '0001-01-01T00:00:00Z', totalSize: 0, currentSize: 0, complete: false, failed: false, canceled: false, objectsDecommissioned: 0 }))).toBe('active');
    expect(poolState(pool({ startTime: '2026-01-01T00:00:00Z', totalSize: 10, currentSize: 5, complete: false, failed: false, canceled: false, objectsDecommissioned: 1 }))).toBe('decommissioning');
    expect(poolState(pool({ startTime: '2026-01-01T00:00:00Z', totalSize: 10, currentSize: 0, complete: true, failed: false, canceled: false, objectsDecommissioned: 1 }))).toBe('decommissioned');
    expect(poolState(pool({ startTime: '2026-01-01T00:00:00Z', totalSize: 10, currentSize: 5, complete: false, failed: true, canceled: false, objectsDecommissioned: 1 }))).toBe('failed');
    expect(poolState(pool({ startTime: '2026-01-01T00:00:00Z', totalSize: 10, currentSize: 5, complete: false, failed: false, canceled: true, objectsDecommissioned: 1 }))).toBe('active');
  });

  it('measures how much has moved', () => {
    expect(movedPercent(pool({ startTime: 'x', totalSize: 200, currentSize: 50, complete: false, failed: false, canceled: false, objectsDecommissioned: 0 }))).toBe(75);
    expect(movedPercent(pool())).toBe(0);
  });
});

describe('DrivesPage', () => {
  const server = { endpoint: 'node1:9000', state: 'online', version: 'v1', drives: [0, 1].map((index) => ({ endpoint: `/d${index}`, state: 'ok', totalspace: 1000, usedspace: 500, availspace: 500, pool_index: index, set_index: 0, disk_index: 0 })) };

  function admin(extra: Record<string, unknown> = {}) {
    return {
      pools: vi.fn(async () => [{ id: 0, cmdline: 'a' }, { id: 1, cmdline: 'b' }]),
      info: vi.fn(async () => ({ servers: [server] })),
      startDecommission: vi.fn(async () => undefined),
      cancelDecommission: vi.fn(async () => undefined),
      ...extra,
    };
  }

  it('shows each pool with the space its drives use', async () => {
    provide(admin());
    const fixture = TestBed.createComponent(DrivesPage);
    fixture.detectChanges();
    await settle(fixture);
    const page = text(fixture);
    expect(page).toContain('Pool 1');
    expect(page).toContain('Pool 2');
    expect(page).toContain('In service');
    expect(fixture.nativeElement.querySelectorAll('section.pool').length).toBe(2);
    fixture.destroy();
  });

  it('asks the user to type the name of the pool before it starts to retire it', async () => {
    const service = admin();
    provide(service);
    const fixture = TestBed.createComponent(DrivesPage);
    fixture.detectChanges();
    await settle(fixture);
    const dialogs = TestBed.inject(DialogService);
    click(fixture.nativeElement, 'Retire this pool');
    await settle(fixture);
    const request = dialogs.current();
    expect(request?.kind === 'confirm' && request.typeToConfirm).toBe('Pool 1');
    dialogs.settle(true);
    await settle(fixture);
    expect(service.startDecommission).toHaveBeenCalledWith(0);
    fixture.destroy();
  });

  it('does not offer to retire the only pool', async () => {
    provide(admin({ pools: vi.fn(async () => [{ id: 0, cmdline: 'a' }]) }));
    const fixture = TestBed.createComponent(DrivesPage);
    fixture.detectChanges();
    await settle(fixture);
    const button = [...fixture.nativeElement.querySelectorAll('button')].find((candidate) => candidate.textContent?.trim() === 'Retire this pool') as HTMLButtonElement;
    expect(button.disabled).toBe(true);
    fixture.destroy();
  });
});

describe('TiersPage', () => {
  const tier = { Version: 'v1', Type: 's3', Name: 'COLD', S3: { Endpoint: 'https://s3.example.com', Bucket: 'archive', Prefix: 'old' } };

  it('reads the place and the kind of a tier the way the server lists it', () => {
    expect(placeOf(tier)).toBe('https://s3.example.com / archive');
    expect(placeOf({ Version: 'v1', Type: 'gcs', Name: 'G', GCS: { Bucket: 'b' } })).toBe('b');
    expect(kindOf({ ...tier, Type: 'azure' })).toBe('azure');
    expect(kindOf({ ...tier, Type: 'unknown' })).toBe('s3');
  });

  it('wants capital letters in the name of a tier', () => {
    expect(tierNameProblem('COLD_1')).toBe(false);
    expect(tierNameProblem('cold')).toBe(true);
    expect(tierNameProblem('A B')).toBe(true);
  });

  it('lists the tiers and checks the connection of one', async () => {
    const verifyTier = vi.fn(async () => undefined);
    provide({ tiers: vi.fn(async () => [tier]), verifyTier });
    const fixture = TestBed.createComponent(TiersPage);
    fixture.detectChanges();
    await settle(fixture);
    expect(text(fixture)).toContain('COLD');
    expect(text(fixture)).toContain('archive');
    click(fixture.nativeElement, 'Check connection');
    await settle(fixture);
    expect(verifyTier).toHaveBeenCalledWith('COLD');
  });

  it('adds a tier of the kind that was chosen, with the name in capitals', async () => {
    const addTier = vi.fn(async (_config: unknown) => undefined);
    provide({ tiers: vi.fn(async () => []), addTier });
    const fixture = TestBed.createComponent(TiersPage);
    fixture.detectChanges();
    await settle(fixture);
    click(fixture.nativeElement, 'Add tier');
    await settle(fixture);
    await type(fixture, '#tier-name', 'cold');
    await type(fixture, '#tier-bucket', 'archive');
    await type(fixture, '#tier-access', 'AK');
    await type(fixture, '#tier-secret', 'SK');
    (fixture.nativeElement.querySelector('form#tier-form') as HTMLFormElement).dispatchEvent(new Event('submit'));
    await settle(fixture);
    expect(addTier).toHaveBeenCalledTimes(1);
    const config = addTier.mock.calls[0][0] as { Name: string; Type: string; S3: { Bucket: string; AccessKey: string } };
    expect(config.Name).toBe('COLD');
    expect(config.Type).toBe('s3');
    expect(config.S3.Bucket).toBe('archive');
    expect(config.S3.AccessKey).toBe('AK');
  });
});
