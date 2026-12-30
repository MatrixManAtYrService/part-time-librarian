// What names a library is one JSON object: the index's pointer (as
// `peerquet pointer` writes it), which may also carry
//
//   "layers":   the pointers of the layers laid over the index, oldest first
//   "template": { "repo", "commit" }: the git repository that describes
//               this kind of library. The page never contacts it.
//
// Each pointer names one snapshot by its manifest id, so the object always
// opens the same thing. A link is that object, base64url, in the fragment:
//
//   #library=<the object>&q=<a search>&off=<layer ids>
//
// A browser never sends the fragment to the server the page came from.
// `?library=` is read too, for links written by hand. Pasting the JSON
// into the page and following the link open the same library; a link is
// the one that can grow too long to pass around.

export function encode(text) {
  let binary = '';
  for (const byte of new TextEncoder().encode(text)) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
}

export function decode(encoded) {
  const binary = atob(encoded.replaceAll('-', '+').replaceAll('_', '/'));
  return new TextDecoder('utf-8', { fatal: true }).decode(Uint8Array.from(binary, c => c.charCodeAt(0)));
}

// The object in `text`, if it is JSON for one; null otherwise.
function object(text) {
  try {
    const value = JSON.parse(text);
    return value && typeof value === 'object' && !Array.isArray(value) ? value : null;
  } catch { return null; }
}

function decoded(encoded) {
  try { return object(decode(encoded)); } catch { return null; }
}

// { library, q, off }: the library a link names (null if it names none),
// the search, and the ids of the layers switched off. `hash` and `search`
// are a location's.
export function readLink(hash, search = '') {
  const params = new URLSearchParams(hash.replace(/^#/, ''));
  const encoded = params.get('library') ?? new URLSearchParams(search).get('library');
  return {
    library: encoded ? decoded(encoded) : null,
    q: params.get('q') ?? '',
    off: (params.get('off') ?? '').split(',').filter(Boolean),
  };
}

export function writeLink({ library, q, off }) {
  const params = new URLSearchParams({ library: encode(JSON.stringify(library)) });
  if (q) params.set('q', q);
  if (off.length) params.set('off', off.join(','));
  return '#' + params;
}

// What someone pasted: a library's JSON, a link to one, or the encoded
// object alone. Returns { library, q, off }, or null if it is none of those.
export function pasted(text) {
  text = text.trim();
  if (text.startsWith('{')) {
    const library = object(text);
    return library && { library, q: '', off: [] };
  }
  if (/[#?]/.test(text)) {
    let link;
    try {
      const address = new URL(text, 'http://none/');
      link = readLink(address.hash, address.search);
    } catch { return null; }
    return link.library && link;
  }
  const library = decoded(text);
  return library && { library, q: '', off: [] };
}

// The layers a library names, as objects; anything else in the list is dropped.
export const layersOf = library =>
  (Array.isArray(library.layers) ? library.layers : []).filter(layer => layer && typeof layer === 'object');

// A layer's pointer in full. To keep links short a layer says only what
// differs from the index it lies over: the pointer version, the trackers and
// the STUN servers are the index's unless the layer names its own. Not where
// the index is served over HTTP: a layer isn't there. A signed pointer is
// left as it was signed.
export const inherit = (base, layer) => layer.sig ? layer : {
  ...Object.fromEntries(['peerquet', 'trackers', 'stun'].filter(key => key in base).map(key => [key, base[key]])),
  ...layer,
};
