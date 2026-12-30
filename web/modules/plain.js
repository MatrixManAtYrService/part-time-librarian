// Every column, plainly. What an item gets when its index names no view,
// or names a module this page doesn't have.

import { el, values } from './dom.js';

export default function plain(item, descriptor) {
  const named = descriptor.columns.map(column => column.name);
  const columns = new Set([descriptor.key, ...named, ...Object.keys(item)]);
  const list = el('dl');
  for (const column of columns) {
    const [text] = values(item, { column });
    if (text) list.append(el('dt', {}, column), el('dd', {}, text));
  }
  return list;
}
