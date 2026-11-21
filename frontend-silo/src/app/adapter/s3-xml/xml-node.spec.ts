// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { XmlNode, XmlText } from './xml-node';

describe('XmlNode', () => {
  it('reads the direct children by name and ignores the namespace', () => {
    const root = XmlNode.parse('<Root xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><A>1</A><B><A>nested</A></B><A>2</A></Root>');
    expect(root.children('A').map((node) => node.value)).toEqual(['1', '2']);
    expect(root.text('A')).toBe('1');
    expect(root.children('B')[0].text('A')).toBe('nested');
    expect(root.text('Missing')).toBe('');
  });

  it('refuses text that is not XML as a failure of the server', () => {
    expect(() => XmlNode.parse('<broken')).toThrowError(expect.objectContaining({ status: 502 }));
  });
});

describe('XmlText', () => {
  it('escapes the characters XML reserves', () => {
    expect(XmlText.escape('a & b < c > "d"')).toBe('a &amp; b &lt; c &gt; &quot;d&quot;');
  });

  it('writes leaves, tags and documents', () => {
    expect(XmlText.leaf('Key', 'a&b')).toBe('<Key>a&amp;b</Key>');
    expect(XmlText.tag('Tag', '<Key>k</Key>')).toBe('<Tag><Key>k</Key></Tag>');
    expect(XmlText.document('Delete', '<x/>')).toBe('<Delete xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><x/></Delete>');
  });
});
