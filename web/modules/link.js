// A column holding a web address, as a link that opens in a new tab.
//   { "module": "link", "column": "url_homepage", "label": "Homepage" }

import { el, httpUrl } from './dom.js';

export default function link(item, settings) {
  const url = httpUrl(item[settings.column]);
  if (!url) return null;
  const label = typeof settings.label === 'string' ? `${settings.label}: ` : '';
  const anchor = el('a', { href: url.href, target: '_blank', rel: 'noopener noreferrer' }, url.host);
  return el('div', { class: 'link' }, label, anchor);
}
