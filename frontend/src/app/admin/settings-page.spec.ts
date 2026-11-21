import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { describe, expect, it, vi } from 'vitest';
import { AdminService } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n } from '../core/i18n';
import { SettingsPage } from './settings-page';

type Fixture = { nativeElement: HTMLElement; detectChanges(): void; whenStable(): Promise<unknown> };

async function settle(fixture: Fixture): Promise<void> {
  for (let round = 0; round < 2; round++) {
    await fixture.whenStable();
    await new Promise((resolve) => setTimeout(resolve));
    fixture.detectChanges();
  }
}

async function type(fixture: Fixture, selector: string, value: string): Promise<void> {
  const input = fixture.nativeElement.querySelector(selector) as HTMLInputElement;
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
const submit = (fixture: Fixture) => (fixture.nativeElement.querySelector('form#config-form') as HTMLFormElement).dispatchEvent(new Event('submit'));

const lines = [
  { subsystem: 'site', target: '', pairs: [{ key: 'name', value: '' }], text: 'site name=', commented: false },
  { subsystem: 'scanner', target: '', pairs: [{ key: 'speed', value: 'default' }, { key: 'alert_excess_versions', value: '100' }], text: 'scanner speed=default', commented: false },
  { subsystem: 'compression', target: '', pairs: [{ key: 'enable', value: 'off' }], text: 'compression enable=off', commented: true },
  { subsystem: 'notify_webhook', target: 'primary', pairs: [{ key: 'enable', value: 'on' }, { key: 'endpoint', value: 'https://x' }], text: 'notify_webhook:primary', commented: false },
];

const helps: Record<string, unknown> = {
  site: { subSys: 'site', description: 'd', multipleTargets: false, keysHelp: [{ key: 'name', type: 'string', description: 'name', optional: true }] },
  scanner: {
    subSys: 'scanner', description: 'd', multipleTargets: false,
    keysHelp: [
      { key: 'speed', type: 'string', description: "speed (default|slowest|slow|fast|fastest) (default: 'default')", optional: true },
      { key: 'alert_excess_versions', type: 'int', description: 'alert', optional: true },
    ],
  },
  notify_webhook: {
    subSys: 'notify_webhook', description: 'd', multipleTargets: true,
    keysHelp: [
      { key: 'enable', type: 'on|off', description: '', optional: false },
      { key: 'endpoint', type: 'url', description: 'where', optional: false },
      { key: 'auth_token', type: 'string', description: 'token', optional: true },
    ],
  },
};

function admin(extra: Record<string, unknown> = {}) {
  return {
    config: vi.fn(async () => lines),
    configHistory: vi.fn(async () => [{ restoreId: 'r1', createTime: '2026-01-01T00:00:00Z', data: 'api requests_max=400' }]),
    configHelp: vi.fn(async (name: string) => helps[name]),
    setConfig: vi.fn(async (_line: string) => false),
    resetConfig: vi.fn(async (_name: string) => false),
    restoreConfig: vi.fn(async (_id: string) => undefined),
    ...extra,
  };
}

async function open(service: Record<string, unknown>) {
  sessionStorage.clear();
  localStorage.clear();
  TestBed.resetTestingModule();
  TestBed.configureTestingModule({ providers: [provideRouter([]), { provide: AdminService, useValue: service }] });
  TestBed.inject(I18n).prefer('en');
  const fixture = TestBed.createComponent(SettingsPage);
  fixture.detectChanges();
  await settle(fixture);
  return fixture;
}

const tab = (fixture: Fixture, name: string) => ([...fixture.nativeElement.querySelectorAll('[role=tab]')] as HTMLElement[]).find((candidate) => candidate.textContent?.trim() === name)!;

describe('SettingsPage', () => {
  it('shows the groups and the subsystems of the chosen one', async () => {
    const fixture = await open(admin());
    expect(text(fixture)).toContain('Site name and place');
    tab(fixture, 'Performance and limits').click();
    await settle(fixture);
    expect(text(fixture)).toContain('Data scanner');
    expect(text(fixture)).not.toContain('Site name and place');
  });

  it('finds a subsystem from any group by search', async () => {
    const fixture = await open(admin());
    await type(fixture, 'input[type=search]', 'webhook');
    expect(text(fixture)).toContain('Webhook');
    expect(fixture.nativeElement.querySelector('[role=tab]')).toBeNull();
  });

  it('sends only the settings that were changed, as a line', async () => {
    const service = admin();
    const fixture = await open(service);
    tab(fixture, 'Performance and limits').click();
    await settle(fixture);
    click(fixture.nativeElement, 'Change');
    await settle(fixture);
    const select = fixture.nativeElement.querySelector('select') as HTMLSelectElement;
    select.value = 'slow';
    select.dispatchEvent(new Event('change'));
    await settle(fixture);
    submit(fixture);
    await settle(fixture);
    expect(service.setConfig).toHaveBeenCalledWith('scanner speed=slow');
  });

  it('sends nothing when nothing changed', async () => {
    const service = admin();
    const fixture = await open(service);
    tab(fixture, 'Performance and limits').click();
    await settle(fixture);
    click(fixture.nativeElement, 'Change');
    await settle(fixture);
    submit(fixture);
    await settle(fixture);
    expect(service.setConfig).not.toHaveBeenCalled();
  });

  it('shows why the server refused a change and keeps the window open', async () => {
    const fixture = await open(admin({ setConfig: vi.fn(async () => Promise.reject(new Error('site name is invalid'))) }));
    click(fixture.nativeElement, 'Change');
    await settle(fixture);
    await type(fixture, '#cfg-name', 'bad name');
    submit(fixture);
    await settle(fixture);
    expect(text(fixture)).toContain('site name is invalid');
    expect(fixture.nativeElement.querySelector('form#config-form')).not.toBeNull();
  });

  it('quotes a value with a space', async () => {
    const service = admin();
    const fixture = await open(service);
    click(fixture.nativeElement, 'Change');
    await settle(fixture);
    await type(fixture, '#cfg-name', 'rack one');
    submit(fixture);
    await settle(fixture);
    expect(service.setConfig).toHaveBeenCalledWith('site name="rack one"');
  });

  it('adds a connection that is switched on, and says when a restart is needed', async () => {
    const service = admin({ setConfig: vi.fn(async (_line: string) => true) });
    const fixture = await open(service);
    tab(fixture, 'Event notifications').click();
    await settle(fixture);
    expect(text(fixture)).toContain('primary');
    click(fixture.nativeElement, 'Add connection');
    await settle(fixture);
    await type(fixture, '#cfg-target', 'second');
    await type(fixture, '#cfg-endpoint', 'https://hooks.example/a');
    submit(fixture);
    await settle(fixture);
    expect(service.setConfig).toHaveBeenCalledWith('notify_webhook:second enable=on endpoint=https://hooks.example/a');
    expect(text(fixture)).toContain('Restart the server to finish');
  });

  it('does not take a connection that has no address or a name that is taken', async () => {
    const fixture = await open(admin());
    tab(fixture, 'Event notifications').click();
    await settle(fixture);
    click(fixture.nativeElement, 'Add connection');
    await settle(fixture);
    await type(fixture, '#cfg-target', 'second');
    const save = fixture.nativeElement.querySelector('button[form=config-form]') as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    await type(fixture, '#cfg-endpoint', 'https://hooks.example/a');
    expect(save.disabled).toBe(false);
    await type(fixture, '#cfg-target', 'primary');
    expect(text(fixture)).toContain('already exists');
    expect(save.disabled).toBe(true);
  });

  it('restores the defaults of a subsystem after a confirmation', async () => {
    const service = admin();
    const fixture = await open(service);
    tab(fixture, 'Performance and limits').click();
    await settle(fixture);
    click(fixture.nativeElement, 'Change');
    await settle(fixture);
    click(fixture.nativeElement, 'Restore the defaults');
    await settle(fixture);
    TestBed.inject(DialogService).settle(true);
    await settle(fixture);
    expect(service.resetConfig).toHaveBeenCalledWith('scanner');
  });

  it('restores an earlier version only when the user confirms, and says that a restart follows', async () => {
    const service = admin();
    const fixture = await open(service);
    click(fixture.nativeElement, 'Change history');
    await settle(fixture);
    const dialogs = TestBed.inject(DialogService);
    click(fixture.nativeElement, 'Restore');
    await settle(fixture);
    dialogs.settle(false);
    await settle(fixture);
    expect(service.restoreConfig).not.toHaveBeenCalled();
    click(fixture.nativeElement, 'Restore');
    await settle(fixture);
    dialogs.settle(true);
    await settle(fixture);
    expect(service.restoreConfig).toHaveBeenCalledWith('r1');
    expect(text(fixture)).toContain('Restart the server to finish');
  });
});
