import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  computed,
  inject,
} from '@angular/core';
import { MatProgressBar } from '@angular/material/progress-bar';
import { MatTab, MatTabContent, MatTabGroup } from '@angular/material/tabs';
import { PermissionService } from '../../../core/permissions/permission.service';
import { SCOPES } from '../../../core/permissions/scopes';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../shared/page-header/page-header';
import { LdapConfigStore } from '../data/ldap-config.store';
import { LdapConfigTab } from '../ldap-config-tab/ldap-config-tab';
import { LdapEntitiesQuery } from '../ldap-entities-query/ldap-entities-query';

/** `identity/ldap/configuration`: the LDAP identity provider and its entity lookups. */
@Component({
  selector: 'app-ldap-config-page',
  imports: [
    ErrorBanner,
    LdapConfigTab,
    LdapEntitiesQuery,
    LoadingState,
    MatProgressBar,
    MatTab,
    MatTabContent,
    MatTabGroup,
    PageHeader,
  ],
  providers: [LdapConfigStore],
  templateUrl: './ldap-config-page.html',
  styleUrl: './ldap-config-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LdapConfigPage implements OnInit {
  protected readonly store = inject(LdapConfigStore);
  private readonly permissions = inject(PermissionService);

  protected readonly canManage = computed(() =>
    this.permissions.can(SCOPES.adminConfigUpdate),
  );
  /** Entity lookups only make sense against an enabled, configured server. */
  protected readonly canQuery = computed(
    () => this.store.state().configured && this.store.state().enabled,
  );

  ngOnInit(): void {
    if (this.canManage()) {
      void this.store.load();
    }
  }
}
