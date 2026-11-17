import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { MatTabLink, MatTabNav, MatTabNavPanel } from '@angular/material/tabs';
import { RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../shared/page-header/page-header';
import { ConfigTransfer } from '../config-transfer/config-transfer';
import { SettingsApi } from '../data/settings-api';
import { injectCanConfigure } from '../data/settings-access';
import { SettingsEvents } from '../data/settings-events';
import { availableSubsystems } from '../data/subsystems';

const DOCS_URL =
  'https://min.io/docs/minio/linux/reference/minio-mc-admin/mc-admin-config.html';

/** `settings/configurations`: header with export/import, one tab per subsystem, help box. */
@Component({
  selector: 'app-settings-page',
  imports: [
    ConfigTransfer,
    ErrorBanner,
    MatIcon,
    MatTabLink,
    MatTabNav,
    MatTabNavPanel,
    PageHeader,
    RouterLink,
    RouterLinkActive,
    RouterOutlet,
  ],
  providers: [SettingsEvents],
  templateUrl: './settings-page.html',
  styleUrl: './settings-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class SettingsPage {
  private readonly api = inject(SettingsApi);
  protected readonly events = inject(SettingsEvents);
  protected readonly canConfigure = injectCanConfigure();
  protected readonly docsUrl = DOCS_URL;
  private readonly serverList = signal<readonly string[]>([]);
  protected readonly tabs = computed(() =>
    availableSubsystems(this.serverList()),
  );

  constructor() {
    void this.loadSubsystems();
  }

  /** A failed list keeps every tab, like the React console does. */
  private async loadSubsystems(): Promise<void> {
    try {
      this.serverList.set(await this.api.listSubsystems());
    } catch {
      this.serverList.set([]);
    }
  }
}
