// What a library's JSON adds to the pointer of its index:
//
//   "layers":   the pointers of the layers laid over the index, oldest first
//   "template": { "repo", "commit" }: the git repository that describes
//               this kind of library. The page never contacts it.
//
// The JSON itself, and the link that carries it (`#library=…`), are read
// and written by peerquet-ui.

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
