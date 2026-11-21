import { ChangeDetectionStrategy, Component, ElementRef, HostListener, inject, input, signal } from '@angular/core';

/**
 * A button that opens a small menu. The items go in as buttons or links; the menu closes when one is chosen, on Escape
 * and on a click outside.
 *
 *   <app-dropdown label="Language"> <ng-container trigger>…</ng-container> <button>…</button> </app-dropdown>
 */
@Component({
  selector: 'app-dropdown',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { class: 'dropdown' },
  styles: `
    :host { position: relative; display: inline-block; }
    .menu { top: calc(100% + 0.25rem); }
    .menu.end { right: 0; }
    .menu.start { left: 0; }
  `,
  template: `
    <button type="button" class="btn ghost" [class.icon]="iconOnly()" aria-haspopup="menu" [attr.aria-expanded]="open()" [attr.aria-label]="label()" (click)="toggle($event)">
      <ng-content select="[trigger]" />
    </button>
    @if (open()) {
      <div class="menu" [class.end]="align() === 'end'" [class.start]="align() === 'start'" role="menu" (click)="choose($event)" (keydown.escape)="close()">
        <ng-content />
      </div>
    }
  `,
})
export class Dropdown {
  readonly label = input.required<string>();
  readonly align = input<'start' | 'end'>('end');
  readonly iconOnly = input(false);
  protected readonly open = signal(false);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);

  protected toggle(event: Event): void {
    event.stopPropagation();
    this.open.update((value) => !value);
  }

  protected close(): void {
    this.open.set(false);
  }

  /** A choice made in the menu closes it. */
  protected choose(event: Event): void {
    if ((event.target as HTMLElement).closest('button, a')) {
      this.close();
    }
  }

  @HostListener('document:click', ['$event'])
  protected outside(event: Event): void {
    if (this.open() && !this.host.nativeElement.contains(event.target as Node)) {
      this.close();
    }
  }

  @HostListener('document:keydown.escape')
  protected escape(): void {
    this.close();
  }
}
