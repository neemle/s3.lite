import { FeatureFlags } from '../../../core/auth/session-store';
import { MenuGroup, MenuItem } from './menu.config';

export type ScopeCheck = (scopes: readonly string[]) => boolean;

function featureAllows(item: MenuItem, features: FeatureFlags): boolean {
  return (
    (!item.requiresFeature || features[item.requiresFeature]) &&
    (!item.hiddenByFeature || !features[item.hiddenByFeature])
  );
}

function visibleItem(
  item: MenuItem,
  features: FeatureFlags,
  allowed: ScopeCheck,
): MenuItem | null {
  if (!featureAllows(item, features)) {
    return null;
  }
  if (item.children) {
    const children = item.children
      .map((child) => visibleItem(child, features, allowed))
      .filter((child): child is MenuItem => child !== null);
    return children.length > 0 ? { ...item, children } : null;
  }
  return !item.scopes || allowed(item.scopes) ? item : null;
}

/** Menu pruned by feature flags and the user's UI permissions; empty groups are dropped. */
export function visibleMenu(
  groups: readonly MenuGroup[],
  features: FeatureFlags,
  allowed: ScopeCheck,
): MenuGroup[] {
  return groups
    .map((group) => ({
      ...group,
      items: group.items
        .map((item) => visibleItem(item, features, allowed))
        .filter((item): item is MenuItem => item !== null),
    }))
    .filter((group) => group.items.length > 0);
}
