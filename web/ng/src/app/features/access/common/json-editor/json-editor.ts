import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
  model,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { jsonError, prettyJson } from '../json-text';

/**
 * Lightweight JSON policy editor: a monospace textarea with live validation and a
 * "Format" action (the React console used CodeMirror; no editor dependency here).
 */
@Component({
  selector: 'app-access-json-editor',
  imports: [MatButton, MatFormField, MatInput, MatLabel],
  templateUrl: './json-editor.html',
  styleUrl: './json-editor.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class JsonEditor {
  readonly label = input('Policy (JSON)');
  readonly rows = input(14);
  readonly readonly = input(false);
  readonly value = model('');

  protected readonly error = computed(() => jsonError(this.value()));

  protected update(event: Event): void {
    this.value.set((event.target as HTMLTextAreaElement).value);
  }

  protected format(): void {
    this.value.update(prettyJson);
  }
}
