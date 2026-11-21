import { TestBed } from '@angular/core/testing';
import { Router, UrlTree, provideRouter } from '@angular/router';
import { describe, expect, it, vi } from 'vitest';
import { AccessService } from './access.service';
import { adminGuard, authGuard } from './auth.guard';
import { SessionService } from './session.service';

function run<T>(guard: () => T): T {
  return TestBed.runInInjectionContext(guard);
}

function setup(access: Partial<Record<keyof AccessService, unknown>>): void {
  sessionStorage.clear();
  TestBed.resetTestingModule();
  TestBed.configureTestingModule({ providers: [provideRouter([]), { provide: AccessService, useValue: access }] });
}

describe('authGuard', () => {
  it('sends a visitor who is not signed in to the login page', () => {
    setup({});
    const result = run(() => authGuard({} as never, {} as never)) as UrlTree;
    expect(TestBed.inject(Router).serializeUrl(result)).toBe('/login');
  });

  it('lets a signed in user pass', () => {
    setup({});
    TestBed.inject(SessionService).signIn({ accessKey: 'a', secretKey: 'b', endpoint: '', region: 'us-east-1' });
    expect(run(() => authGuard({} as never, {} as never))).toBe(true);
  });
});

describe('adminGuard', () => {
  it('lets an administrator in', async () => {
    setup({ isAdmin: () => null, probe: vi.fn(async () => true) });
    expect(await run(() => adminGuard({} as never, {} as never))).toBe(true);
  });

  it('sends anyone else to the files area, also when the answer comes after a wait', async () => {
    setup({ isAdmin: () => null, probe: vi.fn(async () => false) });
    const result = (await run(() => adminGuard({} as never, {} as never))) as UrlTree;
    expect(TestBed.inject(Router).serializeUrl(result)).toBe('/files');
  });

  it('does not ask again once it knows', async () => {
    const probe = vi.fn(async () => true);
    setup({ isAdmin: () => false, probe });
    const result = (await run(() => adminGuard({} as never, {} as never))) as UrlTree;
    expect(TestBed.inject(Router).serializeUrl(result)).toBe('/files');
    expect(probe).not.toHaveBeenCalled();
  });
});
