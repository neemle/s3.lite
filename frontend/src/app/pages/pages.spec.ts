import { TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AdminService } from '../core/admin.service';
import { authGuard } from '../core/auth.guard';
import { S3Service } from '../core/s3.service';
import { SessionService } from '../core/session.service';
import { ToastService } from '../core/toast.service';
import { Buckets } from './buckets';
import { Login } from './login';
import { Shell } from './shell';
import { Users } from './admin/users';

function click(root: HTMLElement, selector: string, label?: string): void {
  const nodes = [...root.querySelectorAll(selector)] as HTMLElement[];
  const node = label ? nodes.find((candidate) => candidate.textContent?.trim() === label) : nodes[0];
  if (!node) {
    throw new Error(`no ${selector} ${label ?? ''}`);
  }
  node.click();
}

async function settle(fixture: { whenStable(): Promise<unknown>; detectChanges(): void }): Promise<void> {
  await fixture.whenStable();
  await new Promise((resolve) => setTimeout(resolve));
  fixture.detectChanges();
}

describe('authGuard', () => {
  beforeEach(() => {
    sessionStorage.clear();
    TestBed.configureTestingModule({ providers: [provideRouter([])] });
  });

  it('lets a signed in user through and sends the others to the login page', () => {
    const run = () => TestBed.runInInjectionContext(() => authGuard({} as never, {} as never));
    expect(String(run())).toBe('/login');
    TestBed.inject(SessionService).signIn({ accessKey: 'a', secretKey: 'b', endpoint: '', region: 'us-east-1' });
    expect(run()).toBe(true);
  });
});

describe('SessionService', () => {
  beforeEach(() => sessionStorage.clear());

  it('keeps the session in the tab and forgets it on sign out', () => {
    TestBed.resetTestingModule();
    const session = TestBed.inject(SessionService);
    expect(session.signedIn()).toBe(false);
    session.signIn({ accessKey: 'ak', secretKey: 'sk', endpoint: 'http://h:1', region: 'r' });
    expect(session.accessKey()).toBe('ak');
    expect(session.origin()).toBe('http://h:1');
    expect(JSON.parse(sessionStorage.getItem('s3lite-console-session')!).accessKey).toBe('ak');
    // A new service in the same tab finds it.
    TestBed.resetTestingModule();
    expect(TestBed.inject(SessionService).signedIn()).toBe(true);
    TestBed.inject(SessionService).signOut();
    expect(sessionStorage.getItem('s3lite-console-session')).toBeNull();
    expect(TestBed.inject(SessionService).origin()).toBe(window.location.origin);
  });

  it('ignores a stored session that is damaged', () => {
    sessionStorage.setItem('s3lite-console-session', '{not json');
    TestBed.resetTestingModule();
    expect(TestBed.inject(SessionService).signedIn()).toBe(false);
    sessionStorage.setItem('s3lite-console-session', JSON.stringify({ accessKey: 'only' }));
    TestBed.resetTestingModule();
    expect(TestBed.inject(SessionService).signedIn()).toBe(false);
  });
});

describe('ToastService', () => {
  it('shows a message, takes it away after its time and tells why a call failed', () => {
    vi.useFakeTimers();
    try {
      TestBed.resetTestingModule();
      const toasts = TestBed.inject(ToastService);
      toasts.success('done');
      toasts.error(new Error('boom'));
      toasts.error('plain');
      expect(toasts.toasts().map((toast) => [toast.kind, toast.text])).toEqual([['success', 'done'], ['error', 'boom'], ['error', 'plain']]);
      toasts.dismiss(toasts.toasts()[0].id);
      expect(toasts.toasts().length).toBe(2);
      vi.advanceTimersByTime(7000);
      expect(toasts.toasts().length).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('Login', () => {
  let s3: { listBuckets: ReturnType<typeof vi.fn> };

  beforeEach(() => {
    sessionStorage.clear();
    s3 = { listBuckets: vi.fn(async () => []) };
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({ providers: [provideRouter([]), { provide: S3Service, useValue: s3 }] });
  });

  async function fill(fixture: { nativeElement: HTMLElement; detectChanges(): void; whenStable(): Promise<unknown> }, key: string, secret: string) {
    const set = async (name: string, value: string) => {
      const input = fixture.nativeElement.querySelector(`input[name=${name}]`) as HTMLInputElement;
      input.value = value;
      input.dispatchEvent(new Event('input'));
      await settle(fixture);
    };
    await set('accessKey', key);
    await set('secretKey', secret);
  }

  it('signs in with the keys and goes to the buckets', async () => {
    const fixture = TestBed.createComponent(Login);
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigateByUrl').mockResolvedValue(true);
    fixture.detectChanges();
    await settle(fixture);
    await fill(fixture, ' admin ', 'secret');
    click(fixture.nativeElement, 'button[type=submit]');
    await settle(fixture);
    expect(s3.listBuckets).toHaveBeenCalled();
    expect(TestBed.inject(SessionService).session()?.accessKey).toBe('admin');
    expect(navigate).toHaveBeenCalledWith('/');
  });

  it('keeps the page and says why when the keys are refused', async () => {
    s3.listBuckets.mockRejectedValueOnce(new Error('signature does not match'));
    const fixture = TestBed.createComponent(Login);
    fixture.detectChanges();
    await settle(fixture);
    await fill(fixture, 'admin', 'wrong');
    click(fixture.nativeElement, 'button[type=submit]');
    await settle(fixture);
    expect(fixture.nativeElement.querySelector('[role=alert]').textContent).toContain('signature does not match');
    expect(TestBed.inject(SessionService).signedIn()).toBe(false);
  });
});

describe('Shell', () => {
  it('shows who is signed in and signs out to the login page', async () => {
    sessionStorage.clear();
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({ providers: [provideRouter([])] });
    TestBed.inject(SessionService).signIn({ accessKey: 'root', secretKey: 's', endpoint: '', region: 'us-east-1' });
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigateByUrl').mockResolvedValue(true);
    const fixture = TestBed.createComponent(Shell);
    fixture.detectChanges();
    expect(fixture.nativeElement.textContent).toContain('root');
    expect([...fixture.nativeElement.querySelectorAll('nav a')].map((a) => (a as HTMLElement).textContent?.trim())).toContain('Users');
    click(fixture.nativeElement, 'nav button', 'Sign out');
    await settle(fixture);
    expect(TestBed.inject(SessionService).signedIn()).toBe(false);
    expect(navigate).toHaveBeenCalledWith('/login');
  });
});

describe('Buckets', () => {
  let s3: { listBuckets: ReturnType<typeof vi.fn>; createBucket: ReturnType<typeof vi.fn>; deleteBucket: ReturnType<typeof vi.fn> };

  beforeEach(() => {
    s3 = {
      listBuckets: vi.fn(async () => [{ name: 'zeta', created: null }, { name: 'alpha', created: new Date('2024-01-02T03:04:05Z') }]),
      createBucket: vi.fn(async () => undefined),
      deleteBucket: vi.fn(async () => undefined),
    };
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({ providers: [provideRouter([]), { provide: S3Service, useValue: s3 }] });
    vi.stubGlobal('confirm', () => true);
  });

  afterEach(() => vi.unstubAllGlobals());

  it('lists the buckets by name, creates one and deletes one', async () => {
    const fixture = TestBed.createComponent(Buckets);
    fixture.detectChanges();
    await settle(fixture);
    const names = () => [...fixture.nativeElement.querySelectorAll('tbody tr')].map((row) => (row as HTMLTableRowElement).cells[0].textContent?.trim());
    expect(names()).toEqual(['alpha', 'zeta']);

    const input = fixture.nativeElement.querySelector('input[name=name]') as HTMLInputElement;
    input.value = ' fresh ';
    input.dispatchEvent(new Event('input'));
    await settle(fixture);
    click(fixture.nativeElement, 'button[type=submit]');
    await settle(fixture);
    expect(s3.createBucket).toHaveBeenCalledWith('fresh');
    expect(s3.listBuckets).toHaveBeenCalledTimes(2);

    click(fixture.nativeElement.querySelectorAll('tbody tr')[0] as HTMLElement, 'button', 'Delete');
    await settle(fixture);
    expect(s3.deleteBucket).toHaveBeenCalledWith('alpha');
  });

  it('says there are no buckets, and tells why a call failed', async () => {
    s3.listBuckets.mockResolvedValueOnce([]);
    const fixture = TestBed.createComponent(Buckets);
    fixture.detectChanges();
    await settle(fixture);
    expect(fixture.nativeElement.textContent).toContain('No buckets yet');
    s3.createBucket.mockRejectedValueOnce(new Error('bucket exists'));
    const input = fixture.nativeElement.querySelector('input[name=name]') as HTMLInputElement;
    input.value = 'x';
    input.dispatchEvent(new Event('input'));
    await settle(fixture);
    click(fixture.nativeElement, 'button[type=submit]');
    await settle(fixture);
    expect(TestBed.inject(ToastService).toasts().some((toast) => toast.text === 'bucket exists')).toBe(true);
  });
});

describe('Users', () => {
  let admin: Record<string, ReturnType<typeof vi.fn>>;

  beforeEach(() => {
    admin = {
      users: vi.fn(async () => ({ bob: { status: 'enabled', policyName: 'readonly', memberOf: ['devs'] }, amy: { status: 'disabled' } })),
      policies: vi.fn(async () => ({ readonly: {}, readwrite: {} })),
      addUser: vi.fn(async () => undefined),
      removeUser: vi.fn(async () => undefined),
      setUserStatus: vi.fn(async () => undefined),
      mapPolicy: vi.fn(async () => undefined),
    };
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({ providers: [{ provide: AdminService, useValue: admin }] });
    vi.stubGlobal('confirm', () => true);
  });

  afterEach(() => vi.unstubAllGlobals());

  it('lists the users with their policies and acts on them', async () => {
    const fixture = TestBed.createComponent(Users);
    fixture.detectChanges();
    await settle(fixture);
    const rows = () => [...fixture.nativeElement.querySelectorAll('tbody tr')] as HTMLTableRowElement[];
    expect(rows().map((row) => row.cells[0].textContent?.trim())).toEqual(['amy', 'bob']);
    expect((rows()[1].querySelector('select') as HTMLSelectElement).value).toBe('readonly');
    expect(rows()[1].cells[3].textContent).toContain('devs');

    click(rows()[0], 'button', 'Enable');
    await settle(fixture);
    expect(admin['setUserStatus']).toHaveBeenCalledWith('amy', true);

    click(rows()[1], 'button', 'Disable');
    await settle(fixture);
    expect(admin['setUserStatus']).toHaveBeenCalledWith('bob', false);

    const select = rows()[1].querySelector('select') as HTMLSelectElement;
    select.value = 'readwrite';
    select.dispatchEvent(new Event('change'));
    await settle(fixture);
    expect(admin['mapPolicy']).toHaveBeenCalledWith('readwrite', 'bob', false);

    click(rows()[1], 'button', 'Delete');
    await settle(fixture);
    expect(admin['removeUser']).toHaveBeenCalledWith('bob');
  });

  it('creates a user only with a secret of 8 characters or more', async () => {
    const fixture = TestBed.createComponent(Users);
    fixture.detectChanges();
    await settle(fixture);
    const type = async (name: string, value: string) => {
      const input = fixture.nativeElement.querySelector(`input[name=${name}]`) as HTMLInputElement;
      input.value = value;
      input.dispatchEvent(new Event('input'));
      await settle(fixture);
    };
    await type('accessKey', 'carol');
    await type('secretKey', 'short');
    expect((fixture.nativeElement.querySelector('button[type=submit]') as HTMLButtonElement).disabled).toBe(true);
    await type('secretKey', 'long-enough');
    expect((fixture.nativeElement.querySelector('button[type=submit]') as HTMLButtonElement).disabled).toBe(false);
    click(fixture.nativeElement, 'button[type=submit]');
    await settle(fixture);
    expect(admin['addUser']).toHaveBeenCalledWith('carol', 'long-enough');
  });
});
