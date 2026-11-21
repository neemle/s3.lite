/** What a rule of a bucket does to the files it covers. */
export type LifecycleAction = 'expire' | 'transition' | 'noncurrent' | 'abort';

export const LIFECYCLE_ACTIONS: LifecycleAction[] = ['expire', 'transition', 'noncurrent', 'abort'];

/** A rule the simple form can show: one thing it does, to the files with a prefix, after a number of days. */
export interface SimpleRule {
  kind: 'simple';
  id: string;
  enabled: boolean;
  prefix: string;
  action: LifecycleAction;
  days: number;
  /** The remote tier files are moved to; only for a transition. */
  tier: string;
}

/** A rule with more in it than the form can show; it is kept as it is and can be switched off or deleted. */
export interface CustomRule {
  kind: 'custom';
  id: string;
  enabled: boolean;
  /** The rule as XML, written back unchanged. */
  xml: string;
}

export type LifecycleRule = SimpleRule | CustomRule;

const NAMESPACE = 'http://s3.amazonaws.com/doc/2006-03-01/';

function first(parent: Element, name: string): Element | null {
  return Array.from(parent.children).find((child) => child.localName === name) ?? null;
}

function text(parent: Element | null, name: string): string {
  return (parent && first(parent, name)?.textContent?.trim()) || '';
}

function days(value: string): number {
  const number = Number(value);
  return Number.isInteger(number) && number > 0 ? number : 0;
}

function escape(value: string): string {
  return value.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

/** The names of the children an element has that the simple form does not know. */
function strangers(element: Element, known: string[]): boolean {
  return Array.from(element.children).some((child) => !known.includes(child.localName));
}

/** The rules of a lifecycle configuration. */
export function parseLifecycle(xml: string): LifecycleRule[] {
  const document = new DOMParser().parseFromString(xml, 'application/xml');
  return Array.from(document.getElementsByTagName('Rule'), (rule) => parseRule(rule));
}

function parseRule(rule: Element): LifecycleRule {
  const id = text(rule, 'ID');
  const enabled = text(rule, 'Status') !== 'Disabled';
  const custom = (): CustomRule => ({ kind: 'custom', id, enabled, xml: new XMLSerializer().serializeToString(rule) });

  const filter = first(rule, 'Filter');
  let prefix = text(rule, 'Prefix');
  if (filter) {
    if (strangers(filter, ['Prefix'])) {
      return custom();
    }
    prefix = text(filter, 'Prefix');
  }
  if (strangers(rule, ['ID', 'Status', 'Filter', 'Prefix', 'Expiration', 'Transition', 'NoncurrentVersionExpiration', 'AbortIncompleteMultipartUpload'])) {
    return custom();
  }
  const found: SimpleRule[] = [];
  const base = { kind: 'simple' as const, id, enabled, prefix, tier: '' };
  const expiration = first(rule, 'Expiration');
  if (expiration) {
    if (strangers(expiration, ['Days']) || !days(text(expiration, 'Days'))) {
      return custom();
    }
    found.push({ ...base, action: 'expire', days: days(text(expiration, 'Days')) });
  }
  const transitions = Array.from(rule.children).filter((child) => child.localName === 'Transition');
  for (const transition of transitions) {
    if (strangers(transition, ['Days', 'StorageClass']) || !days(text(transition, 'Days'))) {
      return custom();
    }
    found.push({ ...base, action: 'transition', days: days(text(transition, 'Days')), tier: text(transition, 'StorageClass') });
  }
  const noncurrent = first(rule, 'NoncurrentVersionExpiration');
  if (noncurrent) {
    if (strangers(noncurrent, ['NoncurrentDays']) || !days(text(noncurrent, 'NoncurrentDays'))) {
      return custom();
    }
    found.push({ ...base, action: 'noncurrent', days: days(text(noncurrent, 'NoncurrentDays')) });
  }
  const abort = first(rule, 'AbortIncompleteMultipartUpload');
  if (abort) {
    if (strangers(abort, ['DaysAfterInitiation']) || !days(text(abort, 'DaysAfterInitiation'))) {
      return custom();
    }
    found.push({ ...base, action: 'abort', days: days(text(abort, 'DaysAfterInitiation')) });
  }
  // A rule that does several things at once is more than the form shows.
  return found.length === 1 ? found[0] : custom();
}

function actionXml(rule: SimpleRule): string {
  switch (rule.action) {
    case 'expire':
      return `<Expiration><Days>${rule.days}</Days></Expiration>`;
    case 'transition':
      return `<Transition><Days>${rule.days}</Days><StorageClass>${escape(rule.tier)}</StorageClass></Transition>`;
    case 'noncurrent':
      return `<NoncurrentVersionExpiration><NoncurrentDays>${rule.days}</NoncurrentDays></NoncurrentVersionExpiration>`;
    case 'abort':
      return `<AbortIncompleteMultipartUpload><DaysAfterInitiation>${rule.days}</DaysAfterInitiation></AbortIncompleteMultipartUpload>`;
  }
}

/** The text of a rule that is switched off or on again, for the custom ones. */
function withStatus(xml: string, enabled: boolean): string {
  return xml.replace(/<Status>[^<]*<\/Status>/, `<Status>${enabled ? 'Enabled' : 'Disabled'}</Status>`);
}

/** The lifecycle configuration of the rules, in the form the server takes. */
export function buildLifecycle(rules: LifecycleRule[]): string {
  const body = rules
    .map((rule) =>
      rule.kind === 'custom'
        ? withStatus(rule.xml, rule.enabled).replace(/ xmlns="[^"]*"/, '')
        : `<Rule><ID>${escape(rule.id)}</ID><Status>${rule.enabled ? 'Enabled' : 'Disabled'}</Status><Filter><Prefix>${escape(rule.prefix)}</Prefix></Filter>${actionXml(rule)}</Rule>`,
    )
    .join('');
  return `<LifecycleConfiguration xmlns="${NAMESPACE}">${body}</LifecycleConfiguration>`;
}

/** A name for a new rule that no other rule has: rule-1, rule-2 … */
export function freshRuleId(rules: LifecycleRule[]): string {
  const taken = new Set(rules.map((rule) => rule.id));
  let number = 1;
  while (taken.has(`rule-${number}`)) {
    number++;
  }
  return `rule-${number}`;
}

/** The rule of the simple form that is valid to save: a positive whole number of days, and a tier for a transition. */
export function ruleProblem(rule: SimpleRule): 'days' | 'tier' | null {
  if (!Number.isInteger(rule.days) || rule.days < 1) {
    return 'days';
  }
  if (rule.action === 'transition' && rule.tier.trim() === '') {
    return 'tier';
  }
  return null;
}

/** A folder as the prefix of a rule: no leading slash, one slash at the end, empty for the whole bucket. */
export function folderPrefix(folder: string): string {
  const trimmed = folder.trim().replace(/^\/+/, '').replace(/\/+$/, '');
  return trimmed === '' ? '' : `${trimmed}/`;
}

/** The statement of a bucket policy that lets anyone read the files. */
export function publicReadPolicy(bucket: string): string {
  return JSON.stringify({ Version: '2012-10-17', Statement: [{ Effect: 'Allow', Principal: { AWS: ['*'] }, Action: ['s3:GetObject'], Resource: [`arn:aws:s3:::${bucket}/*`] }] });
}

function canonical(value: unknown): string {
  if (Array.isArray(value)) {
    return `[${value.map(canonical).join(',')}]`;
  }
  if (value !== null && typeof value === 'object') {
    return `{${Object.keys(value).sort().map((key) => `${JSON.stringify(key)}:${canonical((value as Record<string, unknown>)[key])}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

/** What a bucket policy means for the bucket: not set, the public read of the console, or something else. */
export function accessOf(bucket: string, policy: string | null): 'private' | 'public' | 'custom' {
  if (policy === null || policy.trim() === '') {
    return 'private';
  }
  try {
    const parsed = JSON.parse(policy) as { Statement?: unknown[] };
    if (Array.isArray(parsed.Statement) && parsed.Statement.length === 0) {
      return 'private';
    }
    // The server may write the principal as "*" or {"AWS": ["*"]}; both mean everyone.
    const statements = (parsed.Statement ?? []).map((statement) => {
      const copy = { ...(statement as Record<string, unknown>) };
      const principal = copy['Principal'];
      if (principal === '*' || (principal && typeof principal === 'object' && ['*', ['*']].some((value) => canonical((principal as Record<string, unknown>)['AWS']) === canonical(value)))) {
        copy['Principal'] = { AWS: ['*'] };
      }
      for (const key of ['Action', 'Resource']) {
        if (typeof copy[key] === 'string') {
          copy[key] = [copy[key]];
        }
      }
      delete copy['Sid'];
      return copy;
    });
    const wanted = (JSON.parse(publicReadPolicy(bucket)) as { Statement: unknown[] }).Statement;
    return canonical(statements) === canonical(wanted) ? 'public' : 'custom';
  } catch {
    return 'custom';
  }
}
