import { TestBed } from '@angular/core/testing';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AdminService, tierConfig } from '../../core/admin.service';
import { SessionService } from '../../core/session.service';
import { ToastService } from '../../core/toast.service';
import { Dashboard } from './dashboard';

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
