import {
  ChangeDetectionStrategy,
  Component,
  input,
  model,
} from '@angular/core';
import { MatIconButton } from '@angular/material/button';
import {
  MatFormField,
  MatLabel,
  MatSuffix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';

/** A growing list of free-text names (one input per entry, the last row adds another). */
@Component({
  selector: 'app-ldap-name-list',
  imports: [
    MatFormField,
    MatIcon,
    MatIconButton,
    MatInput,
    MatLabel,
    MatSuffix,
  ],
  templateUrl: './ldap-name-list.html',
  styleUrl: './ldap-name-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LdapNameList {
  readonly label = input.required<string>();
  readonly names = model.required<readonly string[]>();

  protected edit(index: number, event: Event): void {
    const value = (event.target as HTMLInputElement).value;
    this.names.update((all) =>
      all.map((old, i) => (i === index ? value : old)),
    );
  }

  protected add(): void {
    this.names.update((all) => [...all, '']);
  }

  protected remove(index: number): void {
    this.names.update((all) => all.filter((_, i) => i !== index));
  }
}
