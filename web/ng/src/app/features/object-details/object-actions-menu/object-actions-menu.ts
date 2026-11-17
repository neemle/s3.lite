import {
  ChangeDetectionStrategy,
  Component,
  input,
  output,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { MatMenu, MatMenuItem, MatMenuTrigger } from '@angular/material/menu';
import { ActionId, ActionItem } from '../logic/object-actions';

/** "Actions" drop-down of the object panel; the host decides which items are enabled. */
@Component({
  selector: 'app-object-actions-menu',
  imports: [MatButton, MatIcon, MatMenu, MatMenuItem, MatMenuTrigger],
  templateUrl: './object-actions-menu.html',
  styleUrl: './object-actions-menu.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectActionsMenu {
  readonly actions = input.required<readonly ActionItem[]>();
  readonly chosen = output<ActionId>();
}
