import { ChangeDetectionStrategy, Component } from '@angular/core';

/** The mark of the console: a stack of three drives. */
@Component({
  selector: 'app-brand',
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    :host { display: inline-flex; align-items: center; gap: 0.6rem; color: var(--text); font-weight: 650; font-size: 1.05rem; letter-spacing: -0.02em; }
    svg { width: 1.6rem; height: 1.6rem; }
    .bar { fill: var(--accent); }
    .dot { fill: var(--on-accent); }
  `,
  template: `
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect class="bar" x="2" y="3" width="20" height="5" rx="1.6" />
      <rect class="bar" x="2" y="9.5" width="20" height="5" rx="1.6" />
      <rect class="bar" x="2" y="16" width="20" height="5" rx="1.6" />
      <circle class="dot" cx="5.5" cy="5.5" r="0.9" />
      <circle class="dot" cx="5.5" cy="12" r="0.9" />
      <circle class="dot" cx="5.5" cy="18.5" r="0.9" />
    </svg>
    <span>s3.lite</span>
  `,
})
export class Brand {}
