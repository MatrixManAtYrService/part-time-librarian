// One or more columns as a line of text.
//   { "module": "text", "column": "note" }
//   { "module": "text", "columns": ["country", "state", "language"] }

import { el, values } from './dom.js';

export default function text(item, settings) {
  const found = values(item, settings);
  return found.length ? el('div', { class: 'text' }, found.join(' · ')) : null;
}
