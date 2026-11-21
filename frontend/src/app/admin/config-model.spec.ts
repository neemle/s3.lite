import { ConfigLine } from '../core/admin.service';
import { KeyHelp, buildLine, controlFor, defaultOf, groupOf, optionsOf, plainDescription, prettyKey, quoteValue, targetNameProblem, targetsOf, valuesOf } from './config-model';

const help = (key: string, type: string, description = '', optional = true): KeyHelp => ({ key, type, description, optional });

describe('controlFor', () => {
  it('uses a switch for on and off and for booleans', () => {
    expect(controlFor(help('enable', 'on|off'))).toEqual({ kind: 'switch', on: 'on', off: 'off' });
    expect(controlFor(help('enable_http2', 'bool'))).toEqual({ kind: 'switch', on: 'true', off: 'false' });
  });

  it('uses numbers for numbers', () => {
    expect(controlFor(help('requests_max', 'number'))).toEqual({ kind: 'number' });
    expect(controlFor(help('max_io', 'int'))).toEqual({ kind: 'number' });
  });

  it('offers the values the description lists', () => {
    const speed = help('speed', 'string', 'customize scanner speed (default|slowest|slow|fast|fastest) (default: \'default\')');
    expect(optionsOf(speed)).toEqual(['default', 'slowest', 'slow', 'fast', 'fastest']);
    expect(controlFor(speed)).toEqual({ kind: 'choice', options: ['default', 'slowest', 'slow', 'fast', 'fastest'] });
  });

  it('offers the values the type lists and drops the star of the default', () => {
    expect(controlFor(help('format', 'namespace*|access'))).toEqual({ kind: 'choice', options: ['namespace', 'access'] });
  });

  it('hides what looks like a secret', () => {
    expect(controlFor(help('client_secret', 'string'))).toEqual({ kind: 'text', secret: true });
    expect(controlFor(help('auth_token', 'string'))).toEqual({ kind: 'text', secret: true });
    expect(controlFor(help('endpoint', 'url'))).toEqual({ kind: 'text', secret: false });
  });
});

describe('defaults and descriptions', () => {
  it('reads the default from the description or the starred type', () => {
    expect(defaultOf(help('cluster_deadline', 'duration', 'x (default: \'10s\')'))).toBe('10s');
    expect(defaultOf(help('format', 'namespace*|access'))).toBe('namespace');
    expect(defaultOf(help('endpoint', 'url', 'where'))).toBeUndefined();
  });

  it('leaves the note about the default out of the description', () => {
    expect(plainDescription(help('a', 'string', 'set the thing (default: \'1\')'))).toBe('set the thing');
  });

  it('makes a label from a key when nothing better is known', () => {
    expect(prettyKey('requests_max')).toBe('Requests max');
  });
});

describe('lines of the configuration', () => {
  it('quotes a value that has a space or a quote', () => {
    expect(quoteValue('plain')).toBe('plain');
    expect(quoteValue('two words')).toBe('"two words"');
    expect(quoteValue('say "hi"')).toBe('"say \\"hi\\""');
    expect(quoteValue('')).toBe('');
  });

  it('builds the line for a subsystem and for a target of one', () => {
    expect(buildLine('api', '', [{ key: 'requests_max', value: '100' }])).toBe('api requests_max=100');
    expect(buildLine('notify_webhook', 'primary', [{ key: 'enable', value: 'on' }, { key: 'endpoint', value: 'https://x.example/hook' }])).toBe('notify_webhook:primary enable=on endpoint=https://x.example/hook');
  });

  const lines: ConfigLine[] = [
    { subsystem: 'api', target: '', pairs: [{ key: 'requests_max', value: '300' }], text: '', commented: false },
    { subsystem: 'notify_webhook', target: 'a', pairs: [{ key: 'enable', value: 'on' }], text: '', commented: false },
    { subsystem: 'notify_webhook', target: 'b', pairs: [], text: '', commented: true },
    { subsystem: 'notify_webhook', target: '', pairs: [], text: '', commented: true },
  ];

  it('finds the values and the targets of a subsystem', () => {
    expect(valuesOf(lines, 'api', '')).toEqual({ requests_max: '300' });
    expect(valuesOf(lines, 'nothing', '')).toEqual({});
    expect(targetsOf(lines, 'notify_webhook').map((line) => line.target)).toEqual(['a', 'b']);
  });

  it('checks the name of a target', () => {
    expect(targetNameProblem('primary-1')).toBe(false);
    expect(targetNameProblem('has space')).toBe(true);
    expect(targetNameProblem('')).toBe(true);
  });

  it('sorts subsystems into groups, the unknown ones into other', () => {
    expect(groupOf('site')).toBe('general');
    expect(groupOf('notify_kafka')).toBe('notify');
    expect(groupOf('identity_ldap')).toBe('signin');
    expect(groupOf('something_new')).toBe('other');
  });
});
