// A column of comma-separated tags. Choosing one searches for it.
//   { "module": "tags", "column": "tags" }

import { el, values } from './dom.js';

const MOST = 12;

export default function tags(item, settings, page) {
  const [text] = values(item, { column: settings.column });
  const found = (text ?? '').split(',').map(tag => tag.trim()).filter(Boolean);
  if (!found.length) return null;
  const list = el('div', { class: 'tags' });
  for (const tag of found.slice(0, MOST)) {
    const button = el('button', { type: 'button', title: `Search for ${tag}` }, tag);
    button.onclick = () => page.search(tag);
    list.append(button);
  }
  if (found.length > MOST) list.append(el('span', { class: 'quiet' }, `+${found.length - MOST}`));
  return list;
}
