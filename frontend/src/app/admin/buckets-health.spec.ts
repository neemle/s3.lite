import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { AdminService } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n } from '../core/i18n';
import { S3Service } from '../core/s3.service';
import { AdminBucketsPage, splitQuota } from './buckets-page';
import { HealthPage, repairedIn } from './health-page';

type Fixture = { nativeElement: HTMLElement; detectChanges(): void; whenStable(): Promise<unknown>; destroy(): void };

async function settle(fixture: Fixture): Promise<void> {
  for (let round = 0; round < 2; round++) {
    await fixture.whenStable();
    await new Promise((resolve) => setTimeout(resolve));
    fixture.detectChanges();
  }
}

function provide(admin: Record<string, unknown>, s3: Record<string, unknown> = {}): void {
  sessionStorage.clear();
  localStorage.clear();
  TestBed.resetTestingModule();
  TestBed.configureTestingModule({ providers: [provideRouter([]), { provide: AdminService, useValue: admin }, { provide: S3Service, useValue: s3 }] });
  TestBed.inject(I18n).prefer('en');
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

describe('splitQuota', () => {
  it('writes a limit in the biggest unit that divides it', () => {
    expect(splitQuota(2 * 1024 ** 3)).toEqual({ amount: 2, unit: 1 });
    expect(splitQuota(3 * 1024 ** 4)).toEqual({ amount: 3, unit: 2 });
    expect(splitQuota(512 * 1024 ** 2)).toEqual({ amount: 512, unit: 0 });
  });

  it('rounds what no unit divides', () => {
    expect(splitQuota(1024 ** 3 + 5)).toEqual({ amount: 1, unit: 1 });
  });
});

describe('AdminBucketsPage', () => {
  const s3 = { listBuckets: vi.fn(async () => [{ name: 'photos', created: new Date('2026-01-01') }, { name: 'docs', created: null }]), deleteBucket: vi.fn(async (_name: string) => undefined) };
  const usage = { bucketsUsageInfo: { photos: { size: 800, objectsCount: 3 }, docs: { size: 5000, objectsCount: 9 } } };

  function admin(extra: Record<string, unknown> = {}) {
    return { usage: vi.fn(async () => usage), bucketQuota: vi.fn(async (name: string) => (name === 'photos' ? 1000 : 0)), setBucketQuota: vi.fn(async (_name: string, _bytes: number) => undefined), ...extra };
  }

  it('lists the buckets, the biggest first, with how close each is to its limit', async () => {
    provide(admin(), s3);
    const fixture = TestBed.createComponent(AdminBucketsPage);
    fixture.detectChanges();
    await settle(fixture);
    const page = text(fixture);
    expect(page.indexOf('docs')).toBeLessThan(page.indexOf('photos'));
    expect(page).toContain('No limit');
    const bar = fixture.nativeElement.querySelector('.quota .progress span') as HTMLElement;
    expect(bar.getAttribute('style')).toContain('80');
  });

  it('sets a limit in the unit that was chosen', async () => {
    const service = admin();
    provide(service, s3);
    const fixture = TestBed.createComponent(AdminBucketsPage);
    fixture.detectChanges();
    await settle(fixture);
    const component = fixture.componentInstance as unknown as { openQuota(row: unknown): void; patch(change: object): void; saveQuota(): Promise<void> };
    component.openQuota({ name: 'docs', quota: 0 });
    component.patch({ limited: true, amount: 3, unit: 1 });
    await component.saveQuota();
    expect(service.setBucketQuota).toHaveBeenCalledWith('docs', 3 * 1024 ** 3);
  });

  it('removes a limit', async () => {
    const service = admin();
    provide(service, s3);
    const fixture = TestBed.createComponent(AdminBucketsPage);
    fixture.detectChanges();
    await settle(fixture);
    const component = fixture.componentInstance as unknown as { openQuota(row: unknown): void; patch(change: object): void; saveQuota(): Promise<void> };
    component.openQuota({ name: 'photos', quota: 1000 });
    component.patch({ limited: false });
    await component.saveQuota();
    expect(service.setBucketQuota).toHaveBeenCalledWith('photos', 0);
  });

  it('asks for the name of the bucket before it deletes it', async () => {
    provide(admin(), s3);
    const fixture = TestBed.createComponent(AdminBucketsPage);
    fixture.detectChanges();
    await settle(fixture);
    const component = fixture.componentInstance as unknown as { remove(row: unknown): Promise<void> };
    const pending = component.remove({ name: 'docs' });
    const dialogs = TestBed.inject(DialogService);
    const request = dialogs.current();
    expect(request?.kind === 'confirm' && request.typeToConfirm).toBe('docs');
    dialogs.settle(true);
    await pending;
    expect(s3.deleteBucket).toHaveBeenCalledWith('docs');
  });
});

describe('HealthPage', () => {
  const disk = (index: number, state: string) => ({ endpoint: `/d${index}`, state, totalspace: 100, usedspace: 10, availspace: 90, pool_index: 0, set_index: 0, disk_index: index });

  function admin(status: object, extra: Record<string, unknown> = {}) {
    return {
      healStatus: vi.fn(async () => status),
      startHeal: vi.fn(async (_deep: boolean) => ({ clientToken: 'tok' })),
      healProgress: vi.fn(async (_token: string) => ({ Summary: 'finished', Items: [{ Before: { drives: [{ state: 'missing' }] }, After: { drives: [{ state: 'ok' }] } }, { Before: { drives: [{ state: 'ok' }] }, After: { drives: [{ state: 'ok' }] } }] })),
      stopHeal: vi.fn(async () => undefined),
      ...extra,
    };
  }

  it('counts the items that had a copy put back', () => {
    expect(repairedIn({ Summary: 'running', Items: [{ Before: { drives: [{ state: 'missing' }] }, After: { drives: [{ state: 'ok' }] } }, { Before: { drives: [{ state: 'ok' }] }, After: { drives: [{ state: 'ok' }] } }] })).toBe(1);
    expect(repairedIn({ Summary: 'running', Items: null })).toBe(0);
  });

  it('says whether each set is healthy, being repaired or missing drives', async () => {
    provide(admin({ sets: [{ id: '0-0', pool_index: 0, set_index: 0, heal_status: '', heal_priority: '', total_objects: 5, disks: [disk(0, 'ok'), disk(1, 'ok')] }, { id: '0-1', pool_index: 0, set_index: 1, heal_status: '', heal_priority: '', total_objects: 5, disks: [disk(0, 'ok'), disk(1, 'offline')] }, { id: '0-2', pool_index: 0, set_index: 2, heal_status: 'healing', heal_priority: 'x', total_objects: 5, disks: [disk(0, 'ok')] }] }));
    const fixture = TestBed.createComponent(HealthPage);
    fixture.detectChanges();
    await settle(fixture);
    const page = text(fixture);
    expect(page).toContain('Healthy');
    expect(page).toContain('1 drive is down');
    expect(page).toContain('Being repaired');
    fixture.destroy();
  });

  it('warns about servers that do not answer', async () => {
    provide(admin({ offline_nodes: ['node2:9000'], sets: [] }));
    const fixture = TestBed.createComponent(HealthPage);
    fixture.detectChanges();
    await settle(fixture);
    expect(text(fixture)).toContain('node2:9000');
    fixture.destroy();
  });

  it('starts the check after a confirmation and reports what it found when it ends', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout'] });
    try {
      const service = admin({ sets: [] });
      provide(service);
      const fixture = TestBed.createComponent(HealthPage);
      fixture.detectChanges();
      await vi.advanceTimersByTimeAsync(0);
      fixture.detectChanges();
      click(fixture.nativeElement, 'Start the check');
      TestBed.inject(DialogService).settle(true);
      await vi.advanceTimersByTimeAsync(10);
      fixture.detectChanges();
      expect(service.startHeal).toHaveBeenCalledWith(false);
      await vi.advanceTimersByTimeAsync(3500);
      fixture.detectChanges();
      expect(service.healProgress).toHaveBeenCalledWith('tok');
      expect(text(fixture)).toContain('The check is finished');
      expect(text(fixture)).toContain('2 items looked at, 1 repaired');
      fixture.destroy();
    } finally {
      vi.useRealTimers();
    }
  });
});
