import { ChangeDetectionStrategy, Component, computed, input } from '@angular/core';

/**
 * The icons of the console: one set, drawn on a 24 by 24 grid with a round 1.75 stroke, so that they weigh the same next to
 * each other and next to the text. Each icon is a few path strings.
 */
export const ICONS = {
  folder: ['M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z'],
  'folder-plus': ['M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z', 'M12 10v6M9 13h6'],
  file: ['M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z', 'M14 3v5h5'],
  'file-text': ['M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z', 'M14 3v5h5', 'M9 13h6M9 17h6'],
  image: ['M4 5h16v14H4z', 'M4 16l5-5 4 4 3-3 4 4', 'M15.5 9.5h.01'],
  archive: ['M4 4h16v4H4z', 'M5 8v11h14V8', 'M10 12h4'],
  film: ['M4 5h16v14H4z', 'M8 5v14M16 5v14M4 9h4M16 9h4M4 15h4M16 15h4'],
  music: ['M9 18V5l11-2v13', 'M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0z', 'M20 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z'],
  code: ['m8 8-4 4 4 4', 'm16 8 4 4-4 4', 'm14 5-4 14'],
  upload: ['M12 16V4', 'm6 10 6-6 6 6', 'M4 20h16'],
  download: ['M12 4v12', 'm6 10 6 6 6-6', 'M4 20h16'],
  trash: ['M4 7h16', 'M10 11v6M14 11v6', 'M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12', 'M9 7V4h6v3'],
  link: ['M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1', 'M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1'],
  copy: ['M9 9h11v11H9z', 'M5 15H4V4h11v1'],
  search: ['M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14z', 'm20 20-4-4'],
  plus: ['M12 5v14M5 12h14'],
  minus: ['M5 12h14'],
  check: ['m5 12 5 5 9-10'],
  x: ['M6 6l12 12M18 6 6 18'],
  'chevron-right': ['m9 6 6 6-6 6'],
  'chevron-down': ['m6 9 6 6 6-6'],
  'chevron-left': ['m15 6-6 6 6 6'],
  'chevron-up': ['m6 15 6-6 6 6'],
  'arrow-up': ['M12 19V5', 'm6 11 6-6 6 6'],
  sort: ['M8 4v16', 'm4 8 4-4 4 4', 'M16 20V4', 'm12 16 4 4 4-4'],
  user: ['M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8z', 'M4 21a8 8 0 0 1 16 0'],
  users: ['M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7z', 'M2.5 20a6.5 6.5 0 0 1 13 0', 'M16 4.3a3.5 3.5 0 0 1 0 6.4', 'M17.5 14a6.5 6.5 0 0 1 4 6'],
  shield: ['M12 3 4 6v6c0 4.5 3.3 7.8 8 9 4.7-1.2 8-4.5 8-9V6z', 'm9 12 2 2 4-4'],
  key: ['m21 2-9.6 9.6', 'm15.5 7.5 3 3L22 7l-3-3', 'M7.5 21a5.5 5.5 0 1 1 0-11 5.5 5.5 0 0 1 0 11z'],
  lock: ['M5 11h14v10H5z', 'M8 11V7a4 4 0 0 1 8 0v4'],
  drive: ['M3 14h18v5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z', 'm5 14 2-9h10l2 9', 'M7 17h.01M11 17h.01'],
  server: ['M4 4h16v6H4z', 'M4 14h16v6H4z', 'M8 7h.01M8 17h.01'],
  layers: ['m12 3 9 5-9 5-9-5z', 'm3 13 9 5 9-5'],
  bucket: ['m3 7 9-4 9 4v10l-9 4-9-4z', 'm3 7 9 4 9-4', 'M12 11v10'],
  cloud: ['M7 18a5 5 0 1 1 1-9.9 6 6 0 0 1 11.5 2.4A3.8 3.8 0 0 1 18 18z'],
  sliders: ['M4 6h8M16 6h4M14 4v4', 'M4 12h2M10 12h10M8 10v4', 'M4 18h10M18 18h2M16 16v4'],
  sun: ['M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z', 'M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4'],
  moon: ['M20 14.5A8 8 0 0 1 9.5 4 8 8 0 1 0 20 14.5z'],
  monitor: ['M3 5h18v11H3z', 'M8 20h8M12 16v4'],
  globe: ['M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z', 'M3 12h18', 'M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18'],
  logout: ['M9 4H5a1 1 0 0 0-1 1v14a1 1 0 0 0 1 1h4', 'm16 8 4 4-4 4', 'M20 12H9'],
  menu: ['M4 6h16M4 12h16M4 18h16'],
  refresh: ['M20 11a8 8 0 1 0-2.3 5.7', 'M20 4v7h-7'],
  alert: ['M12 4 2.5 20h19z', 'M12 10v4M12 17h.01'],
  info: ['M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z', 'M12 11v5M12 8h.01'],
  'check-circle': ['M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z', 'm8 12 3 3 5-6'],
  'x-circle': ['M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z', 'm9 9 6 6M15 9l-6 6'],
  more: ['M5 12h.01M12 12h.01M19 12h.01'],
  pencil: ['M4 20h4L19 9l-4-4L4 16z', 'm13 7 4 4'],
  eye: ['M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z', 'M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z'],
  'eye-off': ['M9.88 9.88a3 3 0 1 0 4.24 4.24', 'M10.73 5.08A10.43 10.43 0 0 1 12 5c7 0 10 7 10 7a13.16 13.16 0 0 1-1.67 2.68', 'M6.61 6.61A13.526 13.526 0 0 0 2 12s3 7 10 7a9.74 9.74 0 0 0 5.39-1.61', 'M2 2l20 20'],
  home: ['m3 11 9-8 9 8', 'M5 10v10h14V10'],
  activity: ['M3 12h4l3-8 4 16 3-8h4'],
  chart: ['M5 20V10M12 20V4M19 20v-7'],
  pulse: ['M20 8.5C20 5.5 17.5 4 15.5 4c-1.5 0-2.8.8-3.5 2-.7-1.2-2-2-3.5-2C6.5 4 4 5.5 4 8.5 4 14 12 20 12 20s8-6 8-11.5z'],
  tag: ['M3 12V4h8l10 10-8 8z', 'M7.5 7.5h.01'],
  clock: ['M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z', 'M12 7v5l3 2'],
  external: ['M14 4h6v6', 'M20 4 10 14', 'M18 13v6H5V6h6'],
  'file-plus': ['M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z', 'M14 3v5h5', 'M12 12v6M9 15h6'],
  move: ['M5 9l-3 3 3 3M9 5l3-3 3 3M15 19l-3 3-3-3M19 9l3 3-3 3', 'M2 12h20M12 2v20'],
  list: ['M8 6h12M8 12h12M8 18h12', 'M4 6h.01M4 12h.01M4 18h.01'],
  play: ['M7 5v14l12-7z'],
  stop: ['M6 6h12v12H6z'],
  bell: ['M6 9a6 6 0 1 1 12 0c0 6 2 7 2 8H4c0-1 2-2 2-8z', 'M10 21h4'],
  gauge: ['M4 18a8 8 0 1 1 16 0', 'm12 18 4-6'],
} as const satisfies Record<string, readonly string[]>;

export type IconName = keyof typeof ICONS;

/** `<app-icon name="folder" />`; it takes the colour and the size of the text around it unless a size is given. */
@Component({
  selector: 'app-icon',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { 'aria-hidden': 'true', class: 'ico', '[style.width.px]': 'size()', '[style.height.px]': 'size()' },
  styles: ':host { display: inline-flex; flex: none; } svg { width: 100%; height: 100%; }',
  template: `
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
      @for (d of paths(); track $index) {
        <path [attr.d]="d" />
      }
    </svg>
  `,
})
export class Icon {
  readonly name = input.required<IconName>();
  readonly size = input(18);
  protected readonly paths = computed<readonly string[]>(() => ICONS[this.name()]);
}
