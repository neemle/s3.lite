// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { ApiError } from '../signing/signed-http';

/** A read-only view of one element of an XML answer: the children by name and the text, nothing of the DOM leaks out. */
export class XmlNode {
  private constructor(private readonly element: Element) {}

  /** The root element of an XML text; text that is not XML is a failure of the server, not of the caller. */
  static parse(text: string): XmlNode {
    const document = new DOMParser().parseFromString(text, 'application/xml');
    if (document.getElementsByTagName('parsererror').length > 0) {
      throw new ApiError(502, 'The server answered with XML that cannot be read');
    }
    return new XmlNode(document.documentElement);
  }

  /** The direct children with this name (the namespace of the document is ignored). */
  children(name: string): XmlNode[] {
    return Array.from(this.element.children)
      .filter((child) => child.localName === name)
      .map((child) => new XmlNode(child));
  }

  /** The text of the first direct child with this name; empty when there is none. */
  text(name: string): string {
    return this.children(name)[0]?.value ?? '';
  }

  /** The text of this element. */
  get value(): string {
    // An element always has text content (only documents and doctypes have none).
    return this.element.textContent as string;
  }
}

/** Writes the XML bodies of the requests: a tag around raw content, or around text that is escaped. */
export class XmlText {
  static readonly NAMESPACE = 'http://s3.amazonaws.com/doc/2006-03-01/';

  static escape(text: string): string {
    return text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
  }

  /** `<name>text</name>` with the text escaped. */
  static leaf(name: string, text: string): string {
    return `<${name}>${XmlText.escape(text)}</${name}>`;
  }

  /** `<name>content</name>` with content that is XML already. */
  static tag(name: string, content: string): string {
    return `<${name}>${content}</${name}>`;
  }

  /** The root element of a request document, with the namespace S3 documents carry. */
  static document(name: string, content: string): string {
    return `<${name} xmlns="${XmlText.NAMESPACE}">${content}</${name}>`;
  }
}
