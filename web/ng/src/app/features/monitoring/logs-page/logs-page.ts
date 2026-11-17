import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { PermissionService } from '../../../core/permissions/permission.service';
import { SCOPES } from '../../../core/permissions/scopes';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../shared/page-header/page-header';
import { ConsoleLogStore } from '../data/console-log-store';
import { LogLine } from '../log-line/log-line';

/** Rendering cap: the buffer keeps more, the DOM only shows the newest entries. */
const MAX_RENDERED = 500;

export const LOG_TYPES = [
  { value: 'all', label: 'All Log Types' },
  { value: 'minio', label: 's3.lite' },
  { value: 'application', label: 'Application' },
] as const;

/** Live console log viewer over `/ws/console` with node, type, user agent and text filters. */
@Component({
  selector: 'app-logs-page',
  imports: [
    ErrorBanner,
    LogLine,
    MatButton,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatOption,
    MatSelect,
    PageHeader,
  ],
  providers: [ConsoleLogStore],
  templateUrl: './logs-page.html',
  styleUrl: './logs-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LogsPage implements OnInit {
  protected readonly store = inject(ConsoleLogStore);
  private readonly permissions = inject(PermissionService);

  protected readonly logTypes = LOG_TYPES;
  protected readonly logType = signal<string>('all');
  protected readonly node = signal('all');
  protected readonly allowed = () =>
    this.permissions.can(SCOPES.adminConsoleLog);
  protected readonly rendered = computed(() =>
    this.store.visible().slice(0, MAX_RENDERED),
  );

  ngOnInit(): void {
    if (this.allowed()) {
      void this.store.loadNodes();
    }
  }

  protected toggle(): void {
    if (this.store.started()) {
      this.store.stop();
    } else {
      this.store.start(this.logType(), this.node());
    }
  }

  protected filter(event: Event): void {
    this.store.filterText.set((event.target as HTMLInputElement).value);
  }
}
