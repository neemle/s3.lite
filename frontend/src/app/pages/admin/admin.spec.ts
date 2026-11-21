import { TestBed } from '@angular/core/testing';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AdminService, PoolInfo, tierConfig } from '../../core/admin.service';
import { SessionService } from '../../core/session.service';
import { ToastService } from '../../core/toast.service';
import { Config } from './config';
import { Dashboard } from './dashboard';
import { Groups } from './groups';
import { Policies } from './policies';
import { Pools } from './pools';
import { ServiceAccounts } from './service-accounts';
import { Tiers } from './tiers';

type Fixture = { nativeElement: HTMLElement; detectChanges(): void; whenStable(): Promise<unknown> };

async function settle(fixture: Fixture): Promise<void> {
  await fixture.whenStable();
  await new Promise((resolve) => setTimeout(resolve));
  fixture.detectChanges();
}

function button(root: HTMLElement, label: string): HTMLButtonElement {
  const found = [...root.querySelectorAll('button')].find((candidate) => candidate.textContent?.trim() === label);
  if (!found) {
    throw new Error(`no button ${label}`);
  }
  return found as HTMLButtonElement;
}

async function type(fixture: Fixture, selector: string, value: string): Promise<void> {
  const input = fixture.nativeElement.querySelector(selector) as HTMLInputElement | HTMLTextAreaElement;
  input.value = value;
  input.dispatchEvent(new Event('input'));
  await settle(fixture);
}

function provide(admin: Record<string, unknown>): void {
  sessionStorage.clear();
  TestBed.resetTestingModule();
  TestBed.configureTestingModule({ providers: [{ provide: AdminService, useValue: admin }] });
  vi.stubGlobal('confirm', () => true);
}

const text = (fixture: Fixture) => fixture.nativeElement.textContent ?? '';

afterEach(() => vi.unstubAllGlobals());

describe('Dashboard', () => {
  it('shows the status, the drives and the sizes of the buckets', async () => {
    provide({
      info: vi.fn(async () => ({
        mode: 'online',
        deploymentID: 'dep-1',
        buckets: { count: 2 },
        objects: { count: 1500 },
        versions: { count: 1600 },
        deletemarkers: { count: 0 },
        usage: { size: 1024 },
        backend: { backendType: 'Erasure', onlineDisks: 3, offlineDisks: 1, standardSCParity: 2, rrSCParity: 1, totalSets: [1] },
        servers: [{ state: 'online', endpoint: 'node1:9000', version: 'v1', drives: [{ endpoint: '/d1', state: 'ok', totalspace: 1000, usedspace: 250, availspace: 750 }, { endpoint: '/d2', state: 'offline', totalspace: 0, usedspace: 0, availspace: 0 }] }],
      })),
      usage: vi.fn(async () => ({ lastUpdate: '2024-01-02T03:04:05Z', objectsCount: 1500, versionsCount: 1600, deleteMarkersCount: 0, objectsTotalSize: 5 * 1024 * 1024, bucketsCount: 2, bucketsSizes: { small: 10, large: 2048 } })),
    });
    const fixture = TestBed.createComponent(Dashboard);
    fixture.detectChanges();
    await settle(fixture);
    const page = text(fixture);
    expect(page).toContain('online');
    expect(page).toContain('dep-1');
    expect(page).toContain('node1:9000');
    expect(page).toContain('3');
    expect(page).toContain('5.0 MiB');
    expect(page).toContain('/d1');
    // The bigger bucket comes first.
    expect(page.indexOf('large')).toBeLessThan(page.indexOf('small'));
    expect(fixture.nativeElement.querySelector('.bar span').getAttribute('style')).toContain('25');
  });

  it('tells why it cannot load', async () => {
    provide({ info: vi.fn(async () => Promise.reject(new Error('server not initialized'))), usage: vi.fn(async () => ({})) });
    const fixture = TestBed.createComponent(Dashboard);
    fixture.detectChanges();
    await settle(fixture);
    expect(TestBed.inject(ToastService).toasts().map((toast) => toast.text)).toContain('server not initialized');
  });
});

describe('Groups', () => {
  let admin: Record<string, ReturnType<typeof vi.fn>>;

  beforeEach(() => {
    admin = {
      groups: vi.fn(async () => ['ops']),
      group: vi.fn(async (name: string) => ({ name, status: 'enabled', members: ['ann', 'ben'], policy: 'readonly', updatedAt: '2024-01-02T03:04:05Z' })),
      policies: vi.fn(async () => ({ readonly: {}, readwrite: {} })),
      updateGroupMembers: vi.fn(async () => undefined),
      setGroupStatus: vi.fn(async () => undefined),
      mapPolicy: vi.fn(async () => undefined),
    };
    provide(admin);
  });

  it('shows the groups with members and a policy and acts on them', async () => {
    const fixture = TestBed.createComponent(Groups);
    fixture.detectChanges();
    await settle(fixture);
    expect(text(fixture)).toContain('ops');
    expect(text(fixture)).toContain('ann');
    expect((fixture.nativeElement.querySelector('select') as HTMLSelectElement).value).toBe('readonly');

    await type(fixture, 'input[name=group]', 'qa');
    await type(fixture, 'input[name=member]', 'cy');
    (fixture.nativeElement.querySelector('form button[type=submit]') as HTMLButtonElement).click();
    await settle(fixture);
    expect(admin['updateGroupMembers']).toHaveBeenCalledWith('qa', ['cy'], false);

    button(fixture.nativeElement, 'Disable').click();
    await settle(fixture);
    expect(admin['setGroupStatus']).toHaveBeenCalledWith('ops', false);

    (fixture.nativeElement.querySelector('[aria-label="Remove ann"]') as HTMLButtonElement).click();
    await settle(fixture);
    expect(admin['updateGroupMembers']).toHaveBeenCalledWith('ops', ['ann'], true);

    await type(fixture, 'input[aria-label="New member of ops"]', 'dee');
    (fixture.nativeElement.querySelector('.card form button[type=submit]') as HTMLButtonElement).click();
    await settle(fixture);
    expect(admin['updateGroupMembers']).toHaveBeenCalledWith('ops', ['dee'], false);

    const select = fixture.nativeElement.querySelector('select') as HTMLSelectElement;
    select.value = 'readwrite';
    select.dispatchEvent(new Event('change'));
    await settle(fixture);
    expect(admin['mapPolicy']).toHaveBeenCalledWith('readwrite', 'ops', true);
  });

  it('deletes a group by removing its members and then the empty group', async () => {
    const fixture = TestBed.createComponent(Groups);
    fixture.detectChanges();
    await settle(fixture);
    button(fixture.nativeElement, 'Delete').click();
    await settle(fixture);
    expect(admin['updateGroupMembers']).toHaveBeenNthCalledWith(1, 'ops', ['ann', 'ben'], true);
    expect(admin['updateGroupMembers']).toHaveBeenNthCalledWith(2, 'ops', [], true);
  });

  it('says there are no groups', async () => {
    admin['groups'].mockResolvedValueOnce([]);
    const fixture = TestBed.createComponent(Groups);
    fixture.detectChanges();
    await settle(fixture);
    expect(text(fixture)).toContain('No groups');
  });
});

describe('Policies', () => {
  let admin: Record<string, ReturnType<typeof vi.fn>>;

  beforeEach(() => {
    admin = {
      policies: vi.fn(async () => ({ readonly: { Statement: [{}, {}] }, empty: {} })),
      putPolicy: vi.fn(async () => undefined),
      removePolicy: vi.fn(async () => undefined),
    };
    provide(admin);
  });

  it('lists the policies with the number of their statements', async () => {
    const fixture = TestBed.createComponent(Policies);
    fixture.detectChanges();
    await settle(fixture);
    const rows = [...fixture.nativeElement.querySelectorAll('tbody tr')] as HTMLTableRowElement[];
    expect(rows.map((row) => [row.cells[0].textContent?.trim(), row.cells[1].textContent?.trim()])).toEqual([['empty', '0'], ['readonly', '2']]);
  });

  it('does not send a document that is not JSON', async () => {
    const fixture = TestBed.createComponent(Policies);
    fixture.detectChanges();
    await settle(fixture);
    await type(fixture, 'input[name=name]', 'new');
    await type(fixture, 'textarea[name=document]', '{broken');
    (fixture.nativeElement.querySelector('form button[type=submit]') as HTMLButtonElement).click();
    await settle(fixture);
    expect(fixture.nativeElement.querySelector('[role=alert]').textContent).toContain('not JSON');
    expect(admin['putPolicy']).not.toHaveBeenCalled();
  });

  it('saves, edits and deletes a policy and shows what the server refuses', async () => {
    const fixture = TestBed.createComponent(Policies);
    fixture.detectChanges();
    await settle(fixture);
    await type(fixture, 'input[name=name]', 'new');
    await type(fixture, 'textarea[name=document]', '{"Version":"2012-10-17","Statement":[]}');
    (fixture.nativeElement.querySelector('form button[type=submit]') as HTMLButtonElement).click();
    await settle(fixture);
    expect(admin['putPolicy']).toHaveBeenCalledWith('new', { Version: '2012-10-17', Statement: [] });

    const row = () => [...fixture.nativeElement.querySelectorAll('tbody tr')][1] as HTMLTableRowElement;
    button(row() as unknown as HTMLElement, 'Edit').click();
    await settle(fixture);
    expect((fixture.nativeElement.querySelector('input[name=name]') as HTMLInputElement).readOnly).toBe(true);
    expect((fixture.nativeElement.querySelector('textarea[name=document]') as HTMLTextAreaElement).value).toContain('Statement');
    button(fixture.nativeElement, 'Cancel').click();
    await settle(fixture);
    expect((fixture.nativeElement.querySelector('input[name=name]') as HTMLInputElement).readOnly).toBe(false);

    admin['putPolicy'].mockRejectedValueOnce(new Error('malformed policy'));
    await type(fixture, 'input[name=name]', 'bad');
    (fixture.nativeElement.querySelector('form button[type=submit]') as HTMLButtonElement).click();
    await settle(fixture);
    expect(fixture.nativeElement.querySelector('[role=alert]').textContent).toContain('malformed policy');

    button(row() as unknown as HTMLElement, 'Delete').click();
    await settle(fixture);
    expect(admin['removePolicy']).toHaveBeenCalledWith('readonly');
  });
});

describe('ServiceAccounts', () => {
  let admin: Record<string, ReturnType<typeof vi.fn>>;

  beforeEach(() => {
    admin = {
      serviceAccounts: vi.fn(async () => [{ parentUser: 'ann', accountStatus: 'on', impliedPolicy: true, accessKey: 'KEY1', name: 'ci', description: 'for ci', expiration: '1970-01-01T00:00:00Z' }]),
      addServiceAccount: vi.fn(async () => ({ accessKey: 'NEWKEY', secretKey: 'NEWSECRET' })),
      removeServiceAccount: vi.fn(async () => undefined),
    };
    provide(admin);
    TestBed.inject(SessionService).signIn({ accessKey: 'root', secretKey: 's', endpoint: '', region: 'us-east-1' });
  });

  it('lists the accounts of the signed in user first and of another user on request', async () => {
    const fixture = TestBed.createComponent(ServiceAccounts);
    fixture.detectChanges();
    await settle(fixture);
    expect(admin['serviceAccounts']).toHaveBeenCalledWith('root');
    expect(text(fixture)).toContain('KEY1');
    await type(fixture, 'input[name=show]', 'ann');
    (fixture.nativeElement.querySelectorAll('form')[1].querySelector('button[type=submit]') as HTMLButtonElement).click();
    await settle(fixture);
    expect(admin['serviceAccounts']).toHaveBeenLastCalledWith('ann');
  });

  it('shows the secret key of a new account once and deletes an account', async () => {
    const fixture = TestBed.createComponent(ServiceAccounts);
    fixture.detectChanges();
    await settle(fixture);
    await type(fixture, 'input[name=user]', 'ann');
    await type(fixture, 'input[name=name]', 'deploy');
    await type(fixture, 'input[name=description]', 'for deploys');
    (fixture.nativeElement.querySelector('form button[type=submit]') as HTMLButtonElement).click();
    await settle(fixture);
    expect(admin['addServiceAccount']).toHaveBeenCalledWith('ann', 'deploy', 'for deploys');
    expect(fixture.nativeElement.querySelector('[role=status]').textContent).toContain('NEWSECRET');
    button(fixture.nativeElement, 'Done').click();
    await settle(fixture);
    expect(fixture.nativeElement.querySelector('[role=status]')).toBeNull();

    button(fixture.nativeElement, 'Delete').click();
    await settle(fixture);
    expect(admin['removeServiceAccount']).toHaveBeenCalledWith('KEY1');
  });

  it('shows an empty list when the call fails', async () => {
    admin['serviceAccounts'].mockRejectedValueOnce(new Error('no such user'));
    const fixture = TestBed.createComponent(ServiceAccounts);
    fixture.detectChanges();
    await settle(fixture);
    expect(text(fixture)).toContain('No service accounts');
    expect(TestBed.inject(ToastService).toasts().map((toast) => toast.text)).toContain('no such user');
  });
});

describe('Pools', () => {
  const pool = (id: number, info: Partial<NonNullable<PoolInfo['decommissionInfo']>>): PoolInfo => ({
    id,
    cmdline: `/data${id}`,
    decommissionInfo: { startTime: '0001-01-01T00:00:00Z', totalSize: 1000, currentSize: 400, complete: false, failed: false, canceled: false, objectsDecommissioned: 0, ...info },
  });

  it('shows the state of each pool and decommissions a pool when there is another', async () => {
    const admin = {
      pools: vi.fn(async () => [pool(0, {}), pool(1, { startTime: '2024-01-01T00:00:00Z', objectsDecommissioned: 7 }), pool(2, { complete: true }), pool(3, { failed: true })]),
      startDecommission: vi.fn(async () => undefined),
      cancelDecommission: vi.fn(async () => undefined),
    };
    provide(admin);
    const fixture = TestBed.createComponent(Pools);
    fixture.detectChanges();
    await settle(fixture);
    const states = [...fixture.nativeElement.querySelectorAll('.card .badge')].map((badge) => badge.textContent?.trim());
    expect(states).toEqual(['in service', 'decommissioning', 'decommissioned', 'failed']);
    expect(text(fixture)).toContain('7 objects moved');
    button(fixture.nativeElement.querySelectorAll('.card')[0] as HTMLElement, 'Decommission').click();
    await settle(fixture);
    expect(admin.startDecommission).toHaveBeenCalledWith(0);
    button(fixture.nativeElement.querySelectorAll('.card')[1] as HTMLElement, 'Cancel the decommission').click();
    await settle(fixture);
    expect(admin.cancelDecommission).toHaveBeenCalledWith(1);
  });

  it('does not decommission the only pool, and does nothing when the user does not confirm', async () => {
    const admin = { pools: vi.fn(async () => [pool(0, {})]), startDecommission: vi.fn(async () => undefined), cancelDecommission: vi.fn(async () => undefined) };
    provide(admin);
    vi.stubGlobal('confirm', () => false);
    const fixture = TestBed.createComponent(Pools);
    fixture.detectChanges();
    await settle(fixture);
    expect(button(fixture.nativeElement, 'Decommission').disabled).toBe(true);
    button(fixture.nativeElement, 'Decommission').click();
    expect(admin.startDecommission).not.toHaveBeenCalled();
  });

  it('says there are no pools and reports a failure', async () => {
    provide({ pools: vi.fn(async () => Promise.reject(new Error('down'))) });
    const fixture = TestBed.createComponent(Pools);
    fixture.detectChanges();
    await settle(fixture);
    expect(text(fixture)).toContain('No pools');
    expect(TestBed.inject(ToastService).toasts().map((toast) => toast.text)).toContain('down');
  });
});

describe('tierConfig', () => {
  const form = { kind: 's3' as const, name: ' COLD ', endpoint: ' https://remote ', accessKey: ' AK ', secretKey: 'SK', accountName: '', accountKey: '', credentials: '', bucket: ' archive ', prefix: '', region: 'eu', storageClass: '' };

  it('describes an S3 tier and leaves out what the form leaves empty', () => {
    expect(tierConfig(form)).toEqual({ Version: 'v1', Type: 's3', Name: 'COLD', S3: { Name: 'COLD', Endpoint: 'https://remote', Bucket: 'archive', Region: 'eu', AccessKey: 'AK', SecretKey: 'SK' } });
  });

  it('describes an Azure tier by its account', () => {
    const config = tierConfig({ ...form, kind: 'azure', accountName: 'acct', accountKey: 'key', accessKey: 'ignored' });
    expect(config.Type).toBe('azure');
    expect(config.Azure).toEqual({ Name: 'COLD', Endpoint: 'https://remote', Bucket: 'archive', Region: 'eu', AccountName: 'acct', AccountKey: 'key' });
    expect(config.S3).toBeUndefined();
  });

  it('sends the credentials file of a Google tier as base64 of its text, whatever the characters', () => {
    const config = tierConfig({ ...form, kind: 'gcs', credentials: '{"k":"é"}' });
    expect(config.GCS?.Creds).toBe(btoa(String.fromCharCode(...new TextEncoder().encode('{"k":"é"}'))));
    expect(tierConfig({ ...form, kind: 'gcs', credentials: '  ' }).GCS?.Creds).toBeUndefined();
  });
});

describe('Tiers', () => {
  const cold = { Version: 'v1', Type: 's3', Name: 'COLD', S3: { Endpoint: 'https://remote', Bucket: 'archive', Prefix: 'tier/' }, Azure: {}, GCS: {} };

  function admin(): Record<string, ReturnType<typeof vi.fn>> {
    const api = {
      tiers: vi.fn(async () => [cold, { Version: 'v1', Type: 'gcs', Name: 'PLAIN', GCS: { Bucket: 'only-bucket' } }, { Version: 'v1', Type: 'azure', Name: 'BARE' }]),
      addTier: vi.fn(async () => undefined),
      verifyTier: vi.fn(async () => undefined),
      removeTier: vi.fn(async () => undefined),
    };
    provide(api);
    return api;
  }

  it('lists the tiers with the place each one points at', async () => {
    admin();
    const fixture = TestBed.createComponent(Tiers);
    fixture.detectChanges();
    await settle(fixture);
    const rows = [...fixture.nativeElement.querySelectorAll('tbody tr')] as HTMLTableRowElement[];
    expect(rows.map((row) => [row.cells[0].textContent?.trim(), row.cells[1].textContent?.trim(), row.cells[2].textContent?.trim(), row.cells[3].textContent?.trim()])).toEqual([
      ['COLD', 's3', 'https://remote / archive', 'tier/'],
      ['PLAIN', 'gcs', 'only-bucket', '–'],
      ['BARE', 'azure', '–', '–'],
    ]);
  });

  it('verifies and deletes a tier', async () => {
    const api = admin();
    const fixture = TestBed.createComponent(Tiers);
    fixture.detectChanges();
    await settle(fixture);
    const rows = () => [...fixture.nativeElement.querySelectorAll('tbody tr')] as HTMLElement[];
    button(rows()[0], 'Verify').click();
    await settle(fixture);
    expect(api['verifyTier']).toHaveBeenCalledWith('COLD');
    button(rows()[0], 'Delete').click();
    await settle(fixture);
    expect(api['removeTier']).toHaveBeenCalledWith('COLD');
  });

  it('adds a tier from the form and shows what the server refuses', async () => {
    const api = admin();
    const fixture = TestBed.createComponent(Tiers);
    fixture.detectChanges();
    await settle(fixture);
    expect((fixture.nativeElement.querySelector('button[type=submit]') as HTMLButtonElement).disabled).toBe(true);
    await type(fixture, 'input[name=name]', 'WARM');
    await type(fixture, 'input[name=bucket]', 'warm-bucket');
    await type(fixture, 'input[name=accessKey]', 'AK');
    await type(fixture, 'input[name=secretKey]', 'SK');
    (fixture.nativeElement.querySelector('button[type=submit]') as HTMLButtonElement).click();
    await settle(fixture);
    expect(api['addTier']).toHaveBeenCalledWith({ Version: 'v1', Type: 's3', Name: 'WARM', S3: { Name: 'WARM', Bucket: 'warm-bucket', AccessKey: 'AK', SecretKey: 'SK' } });

    api['addTier'].mockRejectedValueOnce(new Error('the backend cannot be reached'));
    await type(fixture, 'input[name=name]', 'BAD');
    await type(fixture, 'input[name=bucket]', 'b');
    (fixture.nativeElement.querySelector('button[type=submit]') as HTMLButtonElement).click();
    await settle(fixture);
    expect(fixture.nativeElement.querySelector('[role=alert]').textContent).toContain('cannot be reached');
  });

  it('shows the fields of the chosen type', async () => {
    admin();
    const fixture = TestBed.createComponent(Tiers);
    fixture.detectChanges();
    await settle(fixture);
    const select = fixture.nativeElement.querySelector('select[name=kind]') as HTMLSelectElement;
    expect(fixture.nativeElement.querySelector('input[name=accessKey]')).not.toBeNull();
    select.value = 'azure';
    select.dispatchEvent(new Event('change'));
    await settle(fixture);
    expect(fixture.nativeElement.querySelector('input[name=accountName]')).not.toBeNull();
    expect(fixture.nativeElement.querySelector('input[name=accessKey]')).toBeNull();
    select.value = 'gcs';
    select.dispatchEvent(new Event('change'));
    await settle(fixture);
    expect(fixture.nativeElement.querySelector('textarea[name=credentials]')).not.toBeNull();
  });

  it('says there are no tiers', async () => {
    provide({ tiers: vi.fn(async () => []) });
    const fixture = TestBed.createComponent(Tiers);
    fixture.detectChanges();
    await settle(fixture);
    expect(text(fixture)).toContain('No tiers');
  });
});

describe('Config', () => {
  let admin: Record<string, ReturnType<typeof vi.fn>>;

  beforeEach(() => {
    admin = {
      config: vi.fn(async () => [
        { subsystem: 'api', target: '', pairs: [{ key: 'requests_max', value: '100' }], text: 'api requests_max=100', commented: false },
        { subsystem: 'compression', target: '', pairs: [], text: 'compression', commented: true },
        { subsystem: 'notify_webhook', target: 'main', pairs: [], text: 'notify_webhook:main', commented: false },
      ]),
      configHistory: vi.fn(async () => [{ restoreId: 'old', createTime: '2024-01-01T00:00:00Z', data: 'api requests_max=50' }, { restoreId: 'new', createTime: '2024-01-02T00:00:00Z', data: 'api requests_max=100' }]),
      setConfig: vi.fn(async () => false),
      restoreConfig: vi.fn(async () => undefined),
    };
    provide(admin);
  });

  it('shows a line for each subsystem, defaults marked, and the history newest first', async () => {
    const fixture = TestBed.createComponent(Config);
    fixture.detectChanges();
    await settle(fixture);
    const page = text(fixture);
    expect(page).toContain('requests_max=');
    expect(page).toContain('notify_webhook');
    expect(page).toContain(':main');
    expect(page).toContain('defaults');
    expect(page).toContain('No keys are set');
    const history = [...fixture.nativeElement.querySelectorAll('tbody tr')].map((row) => (row as HTMLTableRowElement).cells[1].textContent?.trim());
    expect(history).toEqual(['api requests_max=100', 'api requests_max=50']);
  });

  it('saves an edited line and says when the server must restart', async () => {
    admin['setConfig'].mockResolvedValueOnce(true);
    const fixture = TestBed.createComponent(Config);
    fixture.detectChanges();
    await settle(fixture);
    button(fixture.nativeElement.querySelectorAll('.card')[0] as HTMLElement, 'Edit').click();
    await settle(fixture);
    await type(fixture, 'textarea', ' api requests_max=250 ');
    button(fixture.nativeElement, 'Save').click();
    await settle(fixture);
    expect(admin['setConfig']).toHaveBeenCalledWith('api requests_max=250');
    expect(text(fixture)).toContain('must be restarted');
  });

  it('cancels an edit and shows why a save fails', async () => {
    admin['setConfig'].mockRejectedValueOnce(new Error('invalid value'));
    const fixture = TestBed.createComponent(Config);
    fixture.detectChanges();
    await settle(fixture);
    button(fixture.nativeElement.querySelectorAll('.card')[0] as HTMLElement, 'Edit').click();
    await settle(fixture);
    button(fixture.nativeElement, 'Cancel').click();
    await settle(fixture);
    expect(fixture.nativeElement.querySelector('textarea')).toBeNull();
    button(fixture.nativeElement.querySelectorAll('.card')[0] as HTMLElement, 'Edit').click();
    await settle(fixture);
    button(fixture.nativeElement, 'Save').click();
    await settle(fixture);
    expect(TestBed.inject(ToastService).toasts().map((toast) => toast.text)).toContain('invalid value');
    expect(text(fixture)).not.toContain('must be restarted');
  });

  it('restores a change of the history and says that the server must restart to use it', async () => {
    const fixture = TestBed.createComponent(Config);
    fixture.detectChanges();
    await settle(fixture);
    const row = fixture.nativeElement.querySelectorAll('tbody tr')[1] as HTMLElement;
    button(row, 'Restore').click();
    await settle(fixture);
    expect(admin['restoreConfig']).toHaveBeenCalledWith('old');
    expect(text(fixture)).toContain('must be restarted');
    expect(TestBed.inject(ToastService).toasts().map((toast) => toast.text)).toContain('Configuration restored. Restart the server to apply it.');
  });

  it('does not restore what the user does not confirm', async () => {
    vi.stubGlobal('confirm', () => false);
    const fixture = TestBed.createComponent(Config);
    fixture.detectChanges();
    await settle(fixture);
    button(fixture.nativeElement.querySelectorAll('tbody tr')[0] as HTMLElement, 'Restore').click();
    await settle(fixture);
    expect(admin['restoreConfig']).not.toHaveBeenCalled();
  });
});
