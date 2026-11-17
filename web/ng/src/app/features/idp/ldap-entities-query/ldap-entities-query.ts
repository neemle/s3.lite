import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  inject,
  signal,
} from '@angular/core';
import { DatePipe } from '@angular/common';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatHint, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatOption, MatSelect } from '@angular/material/select';
import { LdapEntities } from '../../../api/models/ldap-entities';
import { IdpService } from '../../../api/services/idp.service';
import { PolicyService } from '../../../api/services/policy.service';
import { NotificationService } from '../../../core/layout/notification.service';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import { hasAnyResult, toEntitiesRequest } from '../data/ldap-query';
import { LdapNameList } from '../ldap-name-list/ldap-name-list';
import { LdapResultsBlock } from '../ldap-results-block/ldap-results-block';

/** Looks up the policy mappings of LDAP users, groups and policies. */
@Component({
  selector: 'app-ldap-entities-query',
  imports: [
    DatePipe,
    LdapNameList,
    LdapResultsBlock,
    LoadingState,
    MatButton,
    MatFormField,
    MatHint,
    MatIcon,
    MatLabel,
    MatOption,
    MatSelect,
  ],
  templateUrl: './ldap-entities-query.html',
  styleUrl: './ldap-entities-query.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LdapEntitiesQuery implements OnInit {
  private readonly idp = inject(IdpService);
  private readonly policyApi = inject(PolicyService);
  private readonly notification = inject(NotificationService);

  protected readonly users = signal<readonly string[]>(['']);
  protected readonly groups = signal<readonly string[]>(['']);
  protected readonly policies = signal<readonly string[]>([]);
  protected readonly knownPolicies = signal<readonly string[]>([]);
  protected readonly policiesUnavailable = signal(false);
  protected readonly results = signal<LdapEntities | null>(null);
  protected readonly loading = signal(false);

  ngOnInit(): void {
    void this.loadPolicies();
  }

  protected has(results: LdapEntities): boolean {
    return hasAnyResult(results);
  }

  protected selectPolicies(names: string[]): void {
    this.policies.set(names);
  }

  protected async search(): Promise<void> {
    this.loading.set(true);
    try {
      const body = toEntitiesRequest(
        this.users(),
        this.groups(),
        this.policies(),
      );
      this.results.set(await this.idp.getLdapEntities({ body }));
    } catch (failure) {
      this.notification.error(failure);
    } finally {
      this.loading.set(false);
    }
  }

  private async loadPolicies(): Promise<void> {
    try {
      const res = await this.policyApi.listPolicies();
      const names = (res.policies ?? []).map((policy) => policy.name ?? '');
      this.knownPolicies.set(names.filter((name) => name !== ''));
    } catch {
      this.policiesUnavailable.set(true);
    }
  }
}
