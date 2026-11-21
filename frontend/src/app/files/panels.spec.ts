import { Component, signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { describe, expect, it, vi } from 'vitest';
import { AccessService } from '../core/access.service';
import { AdminService } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n } from '../core/i18n';
import { S3Service } from '../core/s3.service';
import { AccessPanel } from './access-panel';
import { publicReadPolicy } from './lifecycle';
import { RulesPanel } from './rules-panel';

@Component({ imports: [RulesPanel, AccessPanel], template: '<app-rules-panel [bucket]="bucket()" /><app-access-panel [bucket]="bucket()" />' })
class Host {
  readonly bucket = signal('photos');
}

type Fixture = { nativeElement: HTMLElement; detectChanges(): void; whenStable(): Promise<unknown> };

async function settle(fixture: Fixture): Promise<void> {
  for (let round = 0; round < 3; round++) {
    await fixture.whenStable();
    await new Promise((resolve) => setTimeout(resolve));
    fixture.detectChanges();
  }
}

const wrap = (rules: string) => `<LifecycleConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/">${rules}</LifecycleConfiguration>`;
const expireRule = '<Rule><ID>old</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule>';

function setup(s3: Record<string, unknown>, admin = false, tiers: { Name: string }[] = []) {
  sessionStorage.clear();
  localStorage.clear();
  TestBed.resetTestingModule();
  TestBed.configureTestingModule({
    providers: [
      { provide: S3Service, useValue: s3 },
      { provide: AccessService, useValue: { isAdmin: () => admin } },
      { provide: AdminService, useValue: { tiers: vi.fn(async () => tiers) } },
    ],
  });
  TestBed.inject(I18n).prefer('en');
  const fixture = TestBed.createComponent(Host);
  fixture.detectChanges();
  return fixture;
}

const rulesText = (fixture: Fixture) => fixture.nativeElement.querySelector('app-rules-panel')?.textContent ?? '';
const accessText = (fixture: Fixture) => fixture.nativeElement.querySelector('app-access-panel')?.textContent ?? '';

function click(root: Element | null, label: string): void {
  const found = [...(root?.querySelectorAll('button') ?? [])].find((candidate) => candidate.textContent?.trim() === label);
  if (!found) {
    throw new Error(`no button ${label}`);
  }
  found.click();
}

describe('RulesPanel', () => {
  it('says in words what each rule does and where', async () => {
    const fixture = setup({ lifecycle: vi.fn(async () => wrap(expireRule)), bucketPolicy: vi.fn(async () => null) });
    await settle(fixture);
    expect(rulesText(fixture)).toContain('Delete files in logs/ 30 days after they were created');
  });

  it('shows a rule it cannot edit as a custom rule that can still be switched off', async () => {
    const custom = '<Rule><ID>x</ID><Status>Enabled</Status><Filter><And><Prefix>a/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And></Filter><Expiration><Days>5</Days></Expiration></Rule>';
    const setLifecycle = vi.fn(async (_bucket: string, _xml: string) => undefined);
    const fixture = setup({ lifecycle: vi.fn(async () => wrap(custom)), setLifecycle, bucketPolicy: vi.fn(async () => null) });
    await settle(fixture);
    expect(rulesText(fixture)).toContain('Rule with more conditions');
    click(fixture.nativeElement.querySelector('app-rules-panel'), 'Switch off');
    await settle(fixture);
    const xml = setLifecycle.mock.calls[0][1];
    expect(xml).toContain('<Status>Disabled</Status>');
    expect(xml).toContain('<Tag>');
  });

  it('adds a rule and sends all the rules', async () => {
    const setLifecycle = vi.fn(async (_bucket: string, _xml: string) => undefined);
    const fixture = setup({ lifecycle: vi.fn(async () => wrap(expireRule)), setLifecycle, bucketPolicy: vi.fn(async () => null) });
    await settle(fixture);
    const panel = fixture.nativeElement.querySelector('app-rules-panel');
    click(panel, 'Add rule');
    await settle(fixture);
    const days = panel.querySelector('#rule-days') as HTMLInputElement;
    days.value = '7';
    days.dispatchEvent(new Event('input'));
    await settle(fixture);
    (panel.querySelector('form') as HTMLFormElement).dispatchEvent(new Event('submit'));
    await settle(fixture);
    const xml = setLifecycle.mock.calls[0][1];
    expect(setLifecycle.mock.calls[0][0]).toBe('photos');
    expect(xml).toContain('<ID>old</ID>');
    expect(xml).toContain('<ID>rule-1</ID>');
    expect(xml).toContain('<Days>7</Days>');
  });

  it('does not take a number of days that is not a whole number above zero', async () => {
    const fixture = setup({ lifecycle: vi.fn(async () => ''), bucketPolicy: vi.fn(async () => null) });
    await settle(fixture);
    const panel = fixture.nativeElement.querySelector('app-rules-panel');
    click(panel, 'Add rule');
    await settle(fixture);
    const days = panel.querySelector('#rule-days') as HTMLInputElement;
    days.value = '0';
    days.dispatchEvent(new Event('input'));
    await settle(fixture);
    expect(rulesText(fixture)).toContain('whole number of days');
    expect((panel.querySelector('form button[type=submit]') as HTMLButtonElement).disabled).toBe(true);
  });

  it('offers a move to a tier only to an administrator, from the tiers there are', async () => {
    const plain = setup({ lifecycle: vi.fn(async () => ''), bucketPolicy: vi.fn(async () => null) }, false);
    await settle(plain);
    click(plain.nativeElement.querySelector('app-rules-panel'), 'Add rule');
    await settle(plain);
    expect(rulesText(plain)).not.toContain('Move files to a remote tier');

    const admin = setup({ lifecycle: vi.fn(async () => ''), bucketPolicy: vi.fn(async () => null) }, true, [{ Name: 'COLD' }]);
    await settle(admin);
    click(admin.nativeElement.querySelector('app-rules-panel'), 'Add rule');
    await settle(admin);
    expect(rulesText(admin)).toContain('Move files to a remote tier');
  });

  it('removes the configuration when the last rule is deleted', async () => {
    const deleteLifecycle = vi.fn(async (_bucket: string) => undefined);
    const fixture = setup({ lifecycle: vi.fn(async () => wrap(expireRule)), deleteLifecycle, bucketPolicy: vi.fn(async () => null) });
    await settle(fixture);
    (fixture.nativeElement.querySelector('app-rules-panel button.danger') as HTMLButtonElement).click();
    await settle(fixture);
    TestBed.inject(DialogService).settle(true);
    await settle(fixture);
    expect(deleteLifecycle).toHaveBeenCalledWith('photos');
  });
});

describe('AccessPanel', () => {
  it('shows a bucket without a policy as private', async () => {
    const fixture = setup({ lifecycle: vi.fn(async () => ''), bucketPolicy: vi.fn(async () => null) });
    await settle(fixture);
    const radios = [...fixture.nativeElement.querySelectorAll('app-access-panel input[type=radio]')] as HTMLInputElement[];
    expect(radios[0].checked).toBe(true);
    expect(radios[1].checked).toBe(false);
  });

  it('makes a bucket public only after the user confirmed it', async () => {
    const setBucketPolicy = vi.fn(async (_bucket: string, _json: string) => undefined);
    const fixture = setup({ lifecycle: vi.fn(async () => ''), bucketPolicy: vi.fn(async () => null), setBucketPolicy });
    await settle(fixture);
    const dialogs = TestBed.inject(DialogService);
    const radios = () => [...fixture.nativeElement.querySelectorAll('app-access-panel input[type=radio]')] as HTMLInputElement[];
    radios()[1].dispatchEvent(new Event('change'));
    await settle(fixture);
    dialogs.settle(false);
    await settle(fixture);
    expect(setBucketPolicy).not.toHaveBeenCalled();
    radios()[1].dispatchEvent(new Event('change'));
    await settle(fixture);
    dialogs.settle(true);
    await settle(fixture);
    expect(setBucketPolicy).toHaveBeenCalledWith('photos', publicReadPolicy('photos'));
  });

  it('recognizes a public bucket and makes it private by removing the policy', async () => {
    const deleteBucketPolicy = vi.fn(async (_bucket: string) => undefined);
    const fixture = setup({ lifecycle: vi.fn(async () => ''), bucketPolicy: vi.fn(async () => publicReadPolicy('photos')), deleteBucketPolicy });
    await settle(fixture);
    const radios = [...fixture.nativeElement.querySelectorAll('app-access-panel input[type=radio]')] as HTMLInputElement[];
    expect(radios[1].checked).toBe(true);
    radios[0].dispatchEvent(new Event('change'));
    await settle(fixture);
    expect(deleteBucketPolicy).toHaveBeenCalledWith('photos');
  });

  it('does not touch a policy it did not write, unless the user removes it', async () => {
    const deleteBucketPolicy = vi.fn(async (_bucket: string) => undefined);
    const fixture = setup({ lifecycle: vi.fn(async () => ''), bucketPolicy: vi.fn(async () => '{"Statement":[{"Effect":"Deny","Principal":"*","Action":"s3:*","Resource":"*"}]}'), deleteBucketPolicy });
    await settle(fixture);
    expect(accessText(fixture)).toContain('A custom access policy is set');
    const radios = [...fixture.nativeElement.querySelectorAll('app-access-panel input[type=radio]')] as HTMLInputElement[];
    expect(radios.every((radio) => radio.disabled)).toBe(true);
    click(fixture.nativeElement.querySelector('app-access-panel'), 'Remove the policy');
    await settle(fixture);
    TestBed.inject(DialogService).settle(true);
    await settle(fixture);
    expect(deleteBucketPolicy).toHaveBeenCalledWith('photos');
  });
});
