import { Component, signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { describe, expect, it, vi } from 'vitest';
import { DialogService } from '../core/dialog.service';
import { I18n } from '../core/i18n';
import { ObjectVersion, S3Service, parseVersions } from '../core/s3.service';
import { VersionsDialog } from './versions-dialog';

@Component({ imports: [VersionsDialog], template: '<app-versions-dialog [key]="key()" bucket="photos" (changed)="changed = changed + 1" />' })
class Host {
  readonly key = signal<string | null>('docs/a.txt');
  changed = 0;
}

type Fixture = { nativeElement: HTMLElement; detectChanges(): void; whenStable(): Promise<unknown> };

async function settle(fixture: Fixture): Promise<void> {
  for (let round = 0; round < 3; round++) {
    await fixture.whenStable();
    await new Promise((resolve) => setTimeout(resolve));
    fixture.detectChanges();
  }
}

const version = (extra: Partial<ObjectVersion>): ObjectVersion => ({ key: 'docs/a.txt', versionId: 'v1', latest: false, deleteMarker: false, size: 10, modified: new Date('2026-01-01T00:00:00Z'), etag: 'x', ...extra });

function setup(s3: Record<string, unknown>) {
  sessionStorage.clear();
  localStorage.clear();
  TestBed.resetTestingModule();
  TestBed.configureTestingModule({ providers: [{ provide: S3Service, useValue: s3 }] });
  TestBed.inject(I18n).prefer('en');
  const fixture = TestBed.createComponent(Host);
  fixture.detectChanges();
  return fixture;
}

function menu(fixture: Fixture, row: number, label: string): void {
  const rows = fixture.nativeElement.querySelectorAll('tbody tr');
  (rows[row].querySelector('app-dropdown button') as HTMLButtonElement).click();
  fixture.detectChanges();
  const item = [...rows[row].querySelectorAll('.menu button')].find((candidate) => candidate.textContent?.includes(label)) as HTMLButtonElement | undefined;
  if (!item) {
    throw new Error(`no menu item ${label}`);
  }
  item.click();
}

describe('parseVersions', () => {
  it('reads versions and delete markers, newest first', () => {
    const xml = `<ListVersionsResult>
      <Version><Key>a</Key><VersionId>v1</VersionId><IsLatest>false</IsLatest><LastModified>2026-01-01T00:00:00Z</LastModified><ETag>"e1"</ETag><Size>5</Size></Version>
      <DeleteMarker><Key>a</Key><VersionId>m1</VersionId><IsLatest>true</IsLatest><LastModified>2026-01-02T00:00:00Z</LastModified></DeleteMarker>
    </ListVersionsResult>`;
    const versions = parseVersions(xml);
    expect(versions.map((entry) => [entry.versionId, entry.deleteMarker, entry.latest])).toEqual([['m1', true, true], ['v1', false, false]]);
    expect(versions[1]).toMatchObject({ key: 'a', size: 5, etag: 'e1' });
  });

  it('reads an answer without versions', () => {
    expect(parseVersions('<ListVersionsResult></ListVersionsResult>')).toEqual([]);
  });
});

describe('VersionsDialog', () => {
  it('says that there is only the current file when there is nothing else', async () => {
    const fixture = setup({ versions: vi.fn(async () => []) });
    await settle(fixture);
    expect(fixture.nativeElement.textContent).toContain('only the current file');
  });

  it('lets the last version of a bucket that keeps versions be deleted for good', async () => {
    const fixture = setup({ versions: vi.fn(async () => [version({ versionId: 'v9', latest: true })]) });
    await settle(fixture);
    expect(fixture.nativeElement.querySelectorAll('tbody tr').length).toBe(1);
  });

  it('shows a file of a bucket without versions as having nothing more', async () => {
    const fixture = setup({ versions: vi.fn(async () => [version({ versionId: 'null', latest: true })]) });
    await settle(fixture);
    expect(fixture.nativeElement.textContent).toContain('only the current file');
  });

  it('lists the versions with their state', async () => {
    const fixture = setup({ versions: vi.fn(async () => [version({ versionId: 'v2', latest: true }), version({})]) });
    await settle(fixture);
    const text = fixture.nativeElement.textContent ?? '';
    expect(text).toContain('Current');
    expect(text).toContain('Earlier');
    expect(fixture.nativeElement.querySelectorAll('tbody tr').length).toBe(2);
  });

  it('makes an earlier version the current one by copying it over its own key', async () => {
    const copy = vi.fn(async (_bucket: string, _from: string, _to: string, _version?: string) => undefined);
    const fixture = setup({ versions: vi.fn(async () => [version({ versionId: 'v2', latest: true }), version({})]), copy });
    await settle(fixture);
    menu(fixture, 1, 'Make it the current one');
    await settle(fixture);
    expect(copy).toHaveBeenCalledWith('photos', 'docs/a.txt', 'docs/a.txt', 'v1');
    expect(fixture.componentInstance.changed).toBe(1);
  });

  it('brings a deleted file back by taking the delete marker away', async () => {
    const deleteVersion = vi.fn(async (_bucket: string, _key: string, _id: string) => undefined);
    const fixture = setup({ versions: vi.fn(async () => [version({ versionId: 'm1', latest: true, deleteMarker: true }), version({})]), deleteVersion });
    await settle(fixture);
    expect(fixture.nativeElement.textContent).toContain('Deleted');
    menu(fixture, 0, 'Bring the file back');
    await settle(fixture);
    expect(deleteVersion).toHaveBeenCalledWith('photos', 'docs/a.txt', 'm1');
  });

  it('deletes a version for good only after a confirmation', async () => {
    const deleteVersion = vi.fn(async (_bucket: string, _key: string, _id: string) => undefined);
    const fixture = setup({ versions: vi.fn(async () => [version({ versionId: 'v2', latest: true }), version({})]), deleteVersion });
    await settle(fixture);
    const dialogs = TestBed.inject(DialogService);
    menu(fixture, 1, 'Delete this version for good');
    await settle(fixture);
    dialogs.settle(false);
    await settle(fixture);
    expect(deleteVersion).not.toHaveBeenCalled();
    menu(fixture, 1, 'Delete this version for good');
    await settle(fixture);
    dialogs.settle(true);
    await settle(fixture);
    expect(deleteVersion).toHaveBeenCalledWith('photos', 'docs/a.txt', 'v1');
  });
});
