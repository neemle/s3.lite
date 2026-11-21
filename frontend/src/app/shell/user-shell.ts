import { ChangeDetectionStrategy, Component } from '@angular/core';
import { RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import { TranslatePipe } from '../core/i18n';
import { Appearance } from '../shared/appearance';
import { Icon } from '../shared/icon';
import { UploadQueuePanel } from '../files/upload-queue-panel';
import { Brand } from './brand';
import { UserMenu } from './user-menu';

/** The frame of the files area: a bar on top and the page below it. Everything an ordinary user needs is here. */
@Component({
  selector: 'app-user-shell',
  imports: [Appearance, Brand, Icon, RouterLink, RouterLinkActive, RouterOutlet, TranslatePipe, UploadQueuePanel, UserMenu],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    :host { display: grid; grid-template-rows: auto 1fr; grid-template-columns: minmax(0, 1fr); min-height: 100dvh; }
    header { position: sticky; top: 0; z-index: 20; display: flex; align-items: center; gap: var(--s4); height: var(--bar-h); padding: 0 var(--s5); background: var(--surface); border-bottom: 1px solid var(--line); }
    header a.brand-link { color: inherit; text-decoration: none; }
    nav { display: flex; gap: var(--s1); }
    nav a { display: inline-flex; align-items: center; gap: var(--s2); padding: var(--s2) var(--s3); border-radius: var(--r-sm); color: var(--text-2); font-weight: 500; }
    nav a:hover { background: var(--surface-2); color: var(--text); text-decoration: none; }
    nav a.active { background: var(--accent-soft); color: var(--accent); }
    main { min-width: 0; }
    .skip { position: absolute; left: var(--s3); top: -3rem; z-index: 50; padding: var(--s2) var(--s3); background: var(--surface); border-radius: var(--r-sm); }
    .skip:focus { top: var(--s2); }
    @media (max-width: 720px) { header { padding: 0 var(--s3); gap: var(--s2); } }
    @media (max-width: 520px) { nav { display: none; } }
  `,
  template: `
    <a class="skip" href="#main">{{ 'skip.content' | t }}</a>
    <header>
      <a class="brand-link" routerLink="/files"><app-brand /></a>
      <nav [attr.aria-label]="'app.name' | t">
        <a routerLink="/files" routerLinkActive="active"><app-icon name="folder" [size]="16" />{{ 'user.files' | t }}</a>
      </nav>
      <div class="grow"></div>
      <app-appearance />
      <app-user-menu area="files" />
    </header>
    <main id="main"><router-outlet /></main>
    <app-upload-queue-panel />
  `,
})
export class UserShell {}
