// What the modules share. Everything an item holds is somebody else's text:
// it goes into the page as text, never as markup.

export function el(tag, attributes = {}, ...children) {
  const node = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
  node.append(...children);
  return node;
}

// The values of the column or columns a module is set to show, as text,
// leaving out the empty ones.
export function values(item, { column, columns }) {
  return [column, ...(columns ?? [])]
    .filter(name => typeof name === 'string')
    .map(name => item[name])
    .filter(value => value !== undefined && value !== null && value !== '')
    .map(value => (typeof value === 'object' ? JSON.stringify(value) : String(value)));
}

// An address only if it is plain http or https: an index can't make the
// page open anything else.
export function httpUrl(text) {
  try {
    const url = new URL(String(text));
    return url.protocol === 'http:' || url.protocol === 'https:' ? url : null;
  } catch { return null; }
}
