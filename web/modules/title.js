// The item's name, with its icon if the index holds one.
//   { "module": "title", "column": "name", "icon": "icon", "icon_from": "url_favicon" }
//
// `icon` is a column holding the image itself (a small data: address), so
// showing it asks nothing of anyone. `icon_from` is a column holding the
// address the image can be had from. That address is never fetched just to
// show a result: when an item has one and no image, a button offers to
// fetch it, and the image fetched becomes an edit to the item, for others
// to have from the index instead.

import { el, httpUrl, values } from './dom.js';

const SIDE = 64;
// What an index may put in an <img>: a small raster image and nothing else.
const IMAGE = /^data:image\/(png|webp|jpeg);base64,[A-Za-z0-9+/]+=*$/;
const LARGEST = 40000;

function held(item, column) {
  const image = item[column];
  return typeof image === 'string' && image.length <= LARGEST && IMAGE.test(image) ? image : null;
}

// The image at `url`, scaled down and encoded again, as a data: address.
// Fails where the image's site doesn't let other sites' pages read it.
async function copy(url) {
  const response = await fetch(url, {
    mode: 'cors', credentials: 'omit', referrerPolicy: 'no-referrer', signal: AbortSignal.timeout(10000),
  });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  const bitmap = await createImageBitmap(await response.blob());
  const scale = Math.min(1, SIDE / Math.max(bitmap.width, bitmap.height));
  const canvas = el('canvas', { width: Math.max(1, Math.round(bitmap.width * scale)), height: Math.max(1, Math.round(bitmap.height * scale)) });
  canvas.getContext('2d').drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  const image = canvas.toDataURL('image/webp', 0.85);
  // A browser that can't write WebP answers with PNG.
  if (!IMAGE.test(image) || image.length > LARGEST) throw new Error('the image is too large');
  return image;
}

// Addresses whose image was fetched here and could only be shown, or was
// not there: remembered while the page is open, so that results drawn
// again look the same without asking again.
const tried = new Map();

function shown(url) {
  const note = el('span', { class: 'quiet' });
  const box = el('span', { class: 'icon-box' }, note);
  const none = () => { note.textContent = `no icon could be had from ${url.host}`; };
  if (tried.get(url.href) === 'none') return none(), box;
  const image = el('img', { class: 'icon', alt: '', referrerpolicy: 'no-referrer', src: url.href });
  box.prepend(image);
  image.onload = () => {
    tried.set(url.href, 'shown');
    note.textContent = `shown here only: ${url.host} doesn't let a page copy it`;
  };
  image.onerror = () => { tried.set(url.href, 'none'); image.remove(); none(); };
  return box;
}

function fetcher(item, settings, page, url) {
  if (tried.has(url.href)) return shown(url);
  const button = el('button', { type: 'button', class: 'fetch', title: `Fetch ${url.host}'s icon and add it to your edits` }, 'Fetch icon');
  const box = el('span', { class: 'icon-box' }, button);
  button.onclick = async () => {
    button.disabled = true;
    button.textContent = 'Fetching…';
    try {
      await page.edit(item, { [settings.icon]: await copy(url.href) });
    } catch {
      // It can still be shown, though not copied: the browser will draw
      // an image it won't let the page read.
      box.replaceWith(shown(url));
    }
  };
  return box;
}

export default function title(item, settings, page) {
  const [text] = values(item, { column: settings.column });
  if (!text) return null;
  const heading = el('h3', {});
  const image = typeof settings.icon === 'string' ? held(item, settings.icon) : null;
  if (image) heading.append(el('img', { class: 'icon', alt: '', src: image }));
  heading.append(text);
  const url = image || typeof settings.icon !== 'string' ? null : httpUrl(item[settings.icon_from]);
  if (url && page.edit) heading.append(fetcher(item, settings, page, url));
  return heading;
}
