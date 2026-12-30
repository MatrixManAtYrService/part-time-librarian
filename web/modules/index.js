// The page's view modules. An index holds data and nothing that runs: its
// descriptor's `view` lists modules from here by name, each with settings,
// and that is all the say it has in how its items look.
//
//   "view": [ { "module": "title", "column": "name" },
//             { "module": "audio", "column": "url_stream" } ]
//
// A module is a function (item, settings, page) that returns a node, or
// null when the item has nothing for it to show. `page` offers
// search(text), to run a search, and label(item), the item's name. To add
// a module, write it beside these and list it here.

import audio from './audio.js';
import link from './link.js';
import plain from './plain.js';
import tags from './tags.js';
import text from './text.js';
import title from './title.js';

export const modules = { audio, link, tags, text, title };

// The modules a descriptor asks for that this page lacks.
export function missing(descriptor) {
  const asked = (descriptor.view ?? []).map(part => part.module);
  return [...new Set(asked.filter(name => !Object.hasOwn(modules, name)))];
}

// The item's name: what its view's title module shows, or else its key.
export function label(item, descriptor) {
  const part = (descriptor.view ?? []).find(part => part.module === 'title');
  return String(item[part?.column] ?? item[descriptor.key] ?? '');
}

// The nodes that show one item.
export function renderItem(item, descriptor, page) {
  const view = descriptor.view ?? [];
  if (!view.length || missing(descriptor).length) return [plain(item, descriptor)];
  const nodes = [];
  for (const { module, ...settings } of view) {
    try {
      const node = modules[module](item, settings, page);
      if (node) nodes.push(node);
    } catch (e) {
      console.warn(`the ${module} module failed`, e);
    }
  }
  return nodes.length ? nodes : [plain(item, descriptor)];
}
