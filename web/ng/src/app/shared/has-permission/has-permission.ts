import {
  Directive,
  TemplateRef,
  ViewContainerRef,
  computed,
  effect,
  inject,
  input,
} from '@angular/core';
import { PermissionService } from '../../core/permissions/permission.service';
import { CONSOLE_UI_RESOURCE } from '../../core/permissions/scopes';

/**
 * Structural gate on the session permissions.
 *
 *   <button *appHasPermission="'s3:CreateBucket'">Create</button>
 *   <div *appHasPermission="['admin:ListUsers']; resource: 'my-bucket'; matchAll: true">...</div>
 */
@Directive({ selector: '[appHasPermission]' })
export class HasPermission {
  readonly scopes = input.required<string | readonly string[]>({
    alias: 'appHasPermission',
  });
  readonly resource = input<string | readonly string[]>(CONSOLE_UI_RESOURCE, {
    alias: 'appHasPermissionResource',
  });
  readonly matchAll = input(false, { alias: 'appHasPermissionMatchAll' });

  private readonly template = inject(TemplateRef);
  private readonly container = inject(ViewContainerRef);
  private readonly permissions = inject(PermissionService);
  private readonly allowed = computed(() => {
    const scopes = this.scopes();
    return this.permissions.has(
      this.resource(),
      typeof scopes === 'string' ? [scopes] : scopes,
      {
        matchAll: this.matchAll(),
      },
    );
  });

  constructor() {
    effect(() => {
      this.container.clear();
      if (this.allowed()) {
        this.container.createEmbeddedView(this.template);
      }
    });
  }
}
