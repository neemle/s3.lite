import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
} from '@angular/core';
import { LdapEntities } from '../../../api/models/ldap-entities';
import { LdapEntityKind, resultEntries } from '../data/ldap-query';

/** The mappings found for one entity family (groups, users or policies). */
@Component({
  selector: 'app-ldap-results-block',
  templateUrl: './ldap-results-block.html',
  styleUrl: './ldap-results-block.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LdapResultsBlock {
  readonly kind = input.required<LdapEntityKind>();
  readonly results = input.required<LdapEntities>();

  protected readonly entries = computed(() =>
    resultEntries(this.kind(), this.results()),
  );
}
