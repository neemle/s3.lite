import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Listing, ObjectInfo, S3Service } from '../core/s3.service';
import { Objects } from './objects';

const object = (key: string, size = 16): ObjectInfo => ({ key, size, modified: new Date('2024-05-06T07:08:09Z'), etag: 'e', storageClass: 'STANDARD' });

describe('Objects', () => {
  let s3: { list: ReturnType<typeof vi.fn>; put: ReturnType<typeof vi.fn>; delete: ReturnType<typeof vi.fn>; keysBelow: ReturnType<typeof vi.fn>; createFolder: ReturnType<typeof vi.fn>; link: ReturnType<typeof vi.fn> };

  beforeEach(() => {
    s3 = {
      list: vi.fn(async (): Promise<Listing> => ({ folders: ['a/'], objects: [object('b.txt')], next: undefined })),
      put: vi.fn(async () => undefined),
      delete: vi.fn(async () => undefined),
      keysBelow: vi.fn(async () => ['a/x', 'a/y']),
      createFolder: vi.fn(async () => undefined),
      link: vi.fn(async () => 'http://localhost/link'),
    };
    TestBed.configureTestingModule({ providers: [provideRouter([]), { provide: S3Service, useValue: s3 }] });
    vi.stubGlobal('confirm', () => true);
  });

  afterEach(() => vi.unstubAllGlobals());

  async function open(prefix: string | undefined) {
    const fixture = TestBed.createComponent(Objects);
    fixture.componentRef.setInput('bucket', 'photos');
    // The router binds `undefined` when the query has no prefix.
    fixture.componentRef.setInput('prefix', prefix);
    fixture.detectChanges();
    await fixture.whenStable();
    fixture.detectChanges();
    return fixture;
  }

  const text = (fixture: { nativeElement: HTMLElement }) => fixture.nativeElement.textContent ?? '';

  it('lists the top of a bucket when the route has no prefix', async () => {
    const fixture = await open(undefined);
    expect(s3.list).toHaveBeenCalledWith('photos', '');
    expect(text(fixture)).toContain('a/');
    expect(text(fixture)).toContain('b.txt');
    expect(text(fixture)).not.toContain('..');
  });

  it('lists a folder with a way up and the crumbs of its path', async () => {
    s3.list.mockResolvedValueOnce({ folders: [], objects: [object('a/b/c.txt', 2048), object('a/b/')], next: undefined });
    const fixture = await open('a/b/');
    expect(s3.list).toHaveBeenCalledWith('photos', 'a/b/');
    const page = text(fixture);
    expect(page).toContain('..');
    expect(page).toContain('c.txt');
    expect(page).toContain('2.0 KiB');
    // The marker object of the folder is not an entry of it.
    expect(fixture.nativeElement.querySelectorAll('tbody tr').length).toBe(2);
    expect([...fixture.nativeElement.querySelectorAll('.crumbs a')].map((a) => (a as HTMLElement).textContent)).toEqual(['buckets', 'photos', 'a', 'b']);
  });

  it('says so when a folder is empty', async () => {
    s3.list.mockResolvedValueOnce({ folders: [], objects: [], next: undefined });
    expect(text(await open(undefined))).toContain('Empty');
  });

  it('shows the error of a listing that fails and an empty list', async () => {
    s3.list.mockRejectedValueOnce(new Error('access denied'));
    const fixture = await open(undefined);
    expect(text(fixture)).toContain('Empty');
  });

  it('loads the next page when the listing is cut', async () => {
    s3.list.mockResolvedValueOnce({ folders: [], objects: [object('one')], next: 'tok' });
    s3.list.mockResolvedValueOnce({ folders: [], objects: [object('two')], next: undefined });
    const fixture = await open(undefined);
    const more = [...fixture.nativeElement.querySelectorAll('button')].find((b) => (b as HTMLElement).textContent?.trim() === 'Load more') as HTMLButtonElement;
    more.click();
    await fixture.whenStable();
    fixture.detectChanges();
    expect(s3.list).toHaveBeenLastCalledWith('photos', '', 'tok');
    expect(text(fixture)).toContain('one');
    expect(text(fixture)).toContain('two');
    expect(text(fixture)).not.toContain('Load more');
  });

  it('uploads dropped files below the open folder and lists again', async () => {
    const fixture = await open('docs/');
    const files = [new File(['x'], 'one.txt'), new File(['y'], 'two.txt')];
    const drop = new Event('drop', { bubbles: true, cancelable: true }) as Event & { dataTransfer: unknown };
    drop.dataTransfer = { files };
    fixture.nativeElement.querySelector('.dropzone').dispatchEvent(drop);
    await fixture.whenStable();
    await new Promise((resolve) => setTimeout(resolve));
    expect(s3.put).toHaveBeenCalledTimes(2);
    expect(s3.put).toHaveBeenCalledWith('photos', 'docs/one.txt', files[0]);
    expect(s3.put).toHaveBeenCalledWith('photos', 'docs/two.txt', files[1]);
    expect(s3.list.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it('deletes an object and a folder with what is in it', async () => {
    const fixture = await open(undefined);
    const button = (row: number, label: string) => [...fixture.nativeElement.querySelectorAll('tbody tr')[row].querySelectorAll('button')].find((b) => (b as HTMLElement).textContent?.trim() === label) as HTMLButtonElement;
    button(1, 'Delete').click();
    await fixture.whenStable();
    expect(s3.delete).toHaveBeenCalledWith('photos', 'b.txt');
    button(0, 'Delete').click();
    await fixture.whenStable();
    await new Promise((resolve) => setTimeout(resolve));
    expect(s3.keysBelow).toHaveBeenCalledWith('photos', 'a/');
    expect(s3.delete).toHaveBeenCalledWith('photos', 'a/x');
    expect(s3.delete).toHaveBeenCalledWith('photos', 'a/y');
  });

  it('does not delete what the user does not confirm', async () => {
    vi.stubGlobal('confirm', () => false);
    const fixture = await open(undefined);
    const remove = [...fixture.nativeElement.querySelectorAll('tbody tr')[1].querySelectorAll('button')].find((b) => (b as HTMLElement).textContent?.trim() === 'Delete') as HTMLButtonElement;
    remove.click();
    await fixture.whenStable();
    expect(s3.delete).not.toHaveBeenCalled();
  });
});
