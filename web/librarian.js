// The page: opens the index a link points to, with the layers the link
// lays over it; searches it; shows its layers so they can be switched on
// and off; and keeps the edits made here as one more layer, to be saved as
// a patch file or published from this tab.
//
// Every session starts with peers off: the tab reads over HTTP and its
// own storage, and neither asks anything of other readers nor serves them.
// The switch at the top turns that on, and should be turned off again
// before the tab is closed (the page also says goodbye as it closes).
//
// For trying things out, in the query string:
//   ?peers=on     start with peers on
//   ?peers=only   start with peers on, and read from them alone (no HTTP)
//   ?cache=off    keep what is read in memory only
//   ?pane=shut    start with the map of the snapshot folded away

import init, { Engine, Library, readPointer } from './pkg/ptl.js';
import { attachPane } from './pane.js';
import { label, missing, renderItem } from './modules/index.js';
import { inherit, layersOf, pasted, readLink, writeLink } from './share.js';

const PAGE = 30;
const BLOCK = 16384;
// How long to wait for a peer that has a layer before going on without it.
const LAYER_WAIT = 20000;
const PENDING = 'pending';
const $ = id => document.getElementById(id);
const params = new URLSearchParams(location.search);

const size = bytes => (bytes < 1e6 ? `${Math.max(1, Math.round(bytes / 1e3))} KB` : `${(bytes / 1e6).toFixed(1)} MB`);
const count = (n, one, many = one + 's') => `${n} ${n === 1 ? one : many}`;

function el(tag, attributes = {}, ...children) {
  const node = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
  node.append(...children);
  return node;
}

// With no usable library in the link: ask for one.
function ask(problem = '') {
  $('about').textContent = 'Browse, edit and share an index served by the people reading it.';
  $('index').hidden = true;
  $('opener').hidden = false;
  $('problem').textContent = problem;
  const open = () => {
    const link = pasted($('pasted').value);
    if (!link) return void ($('problem').textContent = "That is neither a library's JSON nor a link to one.");
    // Out of the query string, if that is where the last one was.
    const query = new URLSearchParams(location.search);
    query.delete('library');
    const search = query.size ? `?${query}` : '';
    const moving = search !== location.search;
    location.href = `${location.pathname}${search}${writeLink(link)}`;
    // A change to the fragment alone doesn't load the page again.
    if (!moving) location.reload();
  };
  $('open').onclick = open;
  $('chosen').onchange = async () => {
    const [file] = $('chosen').files;
    if (file) $('pasted').value = await file.text();
  };
}

async function start() {
  await init({ module_or_path: new URL('./pkg/ptl_bg.wasm', import.meta.url) });
  const link = readLink(location.hash, location.search);
  if (!link.library) {
    const named = location.hash.length > 1 || params.has('library');
    return ask(named ? 'This link has no library in it that can be read.' : '');
  }
  // The index's own pointer is the object without what the page adds to it.
  const { layers: _, template, ...base } = link.library;

  // A pointer says which snapshot, and where to look for it. Addresses in
  // it may be relative to this page; a tracker's is ws(s).
  let sharing = ['on', 'only'].includes(params.get('peers'));
  const http = params.get('peers') !== 'only';
  const absolute = address => new URL(address, location.href).href;
  const optionsFor = pointer => {
    const options = {
      id: pointer.id,
      iceServers: pointer.stun.length ? [{ urls: pointer.stun }] : [],
      cache: params.get('cache') === 'off' ? false : 'ptl',
      trackers: pointer.trackers.map(t => absolute(t).replace(/^http/, 'ws')),
      // Whether to join the swarm now. Engine.connect() joins it later.
      peers: sharing,
    };
    if (http) options.bases = pointer.bases.map(absolute);
    return options;
  };
  let pointer;
  try { pointer = JSON.parse(readPointer(JSON.stringify(base))); }
  catch (e) { return ask(`This library's pointer can't be read: ${e.message}`); }
  const options = optionsFor(pointer);
  $('about').textContent = options.bases?.length ? 'Opening the index…' : 'Waiting for a peer that has this index…';

  let engine, library, descriptor;
  try {
    engine = await Engine.open(options);
    library = new Library(engine);
    descriptor = JSON.parse(await library.open());
  } catch (e) {
    if (!/peers are off/.test(e.message)) return ask(`This index can't be opened: ${e.message}`);
    // Nothing serves it over HTTP and this browser has no copy: it is the
    // reader's to decide whether to go to peers for it.
    const on = el('button', { class: 'main' }, 'Turn peers on and open it');
    on.onclick = () => { params.set('peers', 'on'); location.search = `?${params}`; };
    $('about').replaceChildren('This index can only be had from other readers. They will see your IP address, and you will serve them what you read. ', on);
    return;
  }

  // The map of the snapshot's blocks, at the right edge; the page makes
  // room for it at whatever width it is.
  const pane = attachPane(engine, { open: params.get('pane') !== 'shut' && innerWidth >= 900 });
  new ResizeObserver(() => {
    document.body.style.setProperty('--pane', `${pane.element.offsetWidth}px`);
  }).observe(pane.element);

  document.title = `${descriptor.title} · part-time librarian`;
  $('title').textContent = descriptor.title;
  const about = () => {
    const s = JSON.parse(engine.stats());
    $('about').textContent = [
      pointer.name,
      `snapshot ${pointer.id.slice(0, 12)}…`,
      `holding ${size(s.held * BLOCK)} of ${size(s.blocks * BLOCK)}`,
      s.link ? count(s.peers, 'peer') : 'peers off',
    ].filter(Boolean).join(' · ');
  };
  about();
  setInterval(about, 1000);

  // The switch: whether this tab is in the swarm, for the index and for
  // every layer it has open.
  const engines = () => [engine, ...linked.map(layer => layer.engine).filter(Boolean)];
  function share(on) {
    sharing = on;
    for (const each of engines()) { if (on) each.connect(); else each.disconnect(); }
    $('peers').checked = on;
    $('peers-note').textContent = on
      ? 'Peers are on: this tab reads from other readers and serves them what it holds. Turn this off before closing the tab, so that nobody is left waiting on you.'
      : 'Peers are off: this tab reads over HTTP and serves nobody. Turning them on lets you read from other readers and serve them; they will see your IP address.';
    showLayers();
    if (on) {
      for (const layer of linked) if (layer.state === 'off') layer.state = 'waiting';
      loadLinked();
    }
  }

  // What the page reads on a search's behalf.
  let read = { bytes: 0, requests: 0 };
  engine.onRead((path, start, end) => { read.bytes += end - start; read.requests++; });

  // The layers the library lays over the index, as it has them: each
  // { named, id, state, about, items, engine }. `named` is the layer's
  // pointer; `state` is 'waiting' until a peer has supplied it, then 'on';
  // 'lost' if none did in time.
  const linked = layersOf(link.library).map(named => {
    try { return { named, id: JSON.parse(readPointer(JSON.stringify(inherit(base, named)))).id, state: 'waiting' }; }
    catch { return { named, id: null, state: 'lost' }; }
  });
  // The library as it now stands: what a link or its JSON carries.
  const current = () => ({
    ...base,
    ...(linked.length ? { layers: linked.map(layer => layer.named) } : {}),
    ...(template === undefined ? {} : { template }),
  });
  const loaded = () => linked.filter(layer => layer.state === 'on');
  // The edits made here: lines of a patch file.
  let ops = [];
  const slot = `ptl:pending:${pointer.id}`;
  const remember = () => {
    try {
      if (ops.length) localStorage.setItem(slot, JSON.stringify(ops));
      else localStorage.removeItem(slot);
    } catch { said('These edits are too large for this browser to remember across a reload. Save them as a patch file.'); }
  };

  const off = new Set(link.off);
  let limit = PAGE, turn = 0;
  const said = text => { $('said').textContent = text; };

  const syncLink = () => {
    // The link is kept in the fragment, wherever it was to begin with.
    const query = new URLSearchParams(location.search);
    query.delete('library');
    const link = writeLink({ library: current(), q: $('q').value.trim(), off: [...off] });
    history.replaceState(null, '', `${location.pathname}${query.size ? `?${query}` : ''}${link}`);
  };

  // What the library numbers the layers after the base: the snapshot's
  // own, then the linked ones that have loaded, then the pending edits.
  const numbered = () => [
    ...descriptor.layers.slice(1).map(layer => ({ id: layer.id, name: layer.title ?? layer.id })),
    ...loaded().map(layer => ({ id: layer.id, name: layer.about?.title || `${layer.id.slice(0, 8)}…` })),
    { id: PENDING, name: 'your edits' },
  ];

  // One change at a time, each from the boxes as they stand when it starts.
  let applying = Promise.resolve();
  function applyLayers() {
    applying = applying.then(() =>
      library.layers(Uint8Array.from(numbered(), layer => (off.has(layer.id) ? 0 : 1)))
    ).catch(e => said(`The layers couldn't be changed: ${e.message}`));
    return applying;
  }

  const page = {
    search(text) {
      $('q').value = text;
      limit = PAGE;
      scrollTo({ top: 0 });
      return search();
    },
    label: item => label(item, descriptor),
    // Changes columns of an item. The change joins the pending edits.
    async edit(item, set) {
      const key = String(item[descriptor.key]);
      const was = Object.fromEntries(Object.keys(set).map(column => [column, item[column] ?? null]));
      const op = { key, set, was };
      await library.edit(JSON.stringify(op));
      ops.push(op);
      remember();
      showLayers();
      await search();
    },
  };

  async function search() {
    const mine = ++turn;
    const text = $('q').value;
    syncLink();
    if (!text.trim()) {
      $('results').replaceChildren();
      $('more').hidden = true;
      $('status').textContent = lacking.length
        ? `This index asks for ${lacking.join(', ')}, which this page doesn't have; items are shown plainly.`
        : '';
      return;
    }
    read = { bytes: 0, requests: 0 };
    const began = performance.now();
    let hits;
    try { hits = JSON.parse(await library.search(text, limit + 1)); }
    catch (e) {
      if (mine === turn) { $('status').textContent = `The search failed: ${e.message}`; $('status').classList.add('bad'); }
      return;
    }
    if (mine !== turn) return;
    const ms = Math.round(performance.now() - began);
    const more = hits.length > limit;
    hits = hits.slice(0, limit);
    $('status').classList.remove('bad');
    $('status').textContent = (hits.length ? `${more ? 'The first ' : ''}${count(hits.length, 'result')}` : 'Nothing found') +
      ` · ${ms} ms · ` + (read.requests ? `read ${size(read.bytes)} in ${count(read.requests, 'request')}` : 'nothing new read');
    const names = numbered();
    $('results').replaceChildren(...hits.map(hit => {
      const item = el('li', { class: 'item' }, ...renderItem(hit.item, descriptor, page));
      if (hit.layer > 0) {
        const from = names[hit.layer - 1];
        item.append(el('span', { class: 'from' }, from?.id === PENDING ? 'from your edits' : `from layer ${from?.name ?? hit.layer}`));
      }
      return item;
    }));
    $('more').hidden = !more;
    window.result = { text, hits, ms, read: { ...read }, more };
  }

  // What each linked layer's own swarm is doing, beside its line: a layer is
  // a snapshot of its own, with its own peers, apart from the index's.
  let swarms = [];
  setInterval(() => {
    for (const [note, layer] of swarms) {
      const s = JSON.parse(layer.stats());
      note.textContent = s.link
        ? `  // ${count(s.peers, 'peer')} on this layer, ${count(s.served, 'block')} served to them`
        : '  // not in this layer\'s swarm: peers are off';
    }
  }, 1000);

  // The layers, as JSON: one to a line, each with a box that takes it out
  // of the index or puts it back.
  function showLayers() {
    const json = fields => {
      const line = el('span', { class: 'json' }, '{ ');
      Object.entries(fields).filter(([, value]) => value !== undefined && value !== null && value !== '').forEach(([key, value], i) => {
        if (i) line.append(', ');
        line.append(el('span', { class: 'key' }, `${JSON.stringify(key)}: `), JSON.stringify(value));
      });
      line.append(' }');
      return line;
    };
    const lines = [
      ...descriptor.layers.map((layer, n) => ({ id: layer.id, fields: layer, base: n === 0 })),
      ...linked.map(layer => ({
        id: layer.id,
        engine: layer.engine,
        fields: { layer: layer.id ? `${layer.id.slice(0, 12)}…` : 'unreadable', ...layer.about, items: layer.items },
        note: { waiting: 'waiting for a peer that has it…', lost: 'no peer has it right now', off: 'only peers have it: turn peers on' }[layer.state],
      })),
      ...(ops.length ? [{ id: PENDING, fields: { pending: true, edits: ops.length, items: library.pendingCount() } }] : []),
    ];
    const box = $('layers');
    swarms = [];
    box.replaceChildren(el('div', { class: 'mark' }, '"layers": ['));
    lines.forEach((layer, n) => {
      const check = el('input', { type: 'checkbox' });
      check.checked = !layer.note && !off.has(layer.id);
      // The base holds the term index; there is no index without it.
      if (layer.base) { check.disabled = true; check.title = 'The base layer is always on'; }
      if (layer.note) check.disabled = true;
      const row = el('label', {}, check, json(layer.fields), n < lines.length - 1 ? ',' : '');
      if (layer.note) row.append(el('span', { class: 'mark' }, `  // ${layer.note}`));
      if (layer.engine && !layer.note) {
        const note = el('span', { class: 'mark' });
        row.append(note);
        swarms.push([note, layer.engine]);
      }
      row.classList.toggle('off', !check.checked);
      check.onchange = async () => {
        if (check.checked) off.delete(layer.id); else off.add(layer.id);
        row.classList.toggle('off', !check.checked);
        await applyLayers();
        search();
      };
      box.append(row);
    });
    box.append(el('div', { class: 'mark' }, ']'));
    $('pending').hidden = !ops.length;
    $('publish').disabled = !sharing || !options.trackers.length;
    $('publish').title = !options.trackers.length
      ? 'This index names no tracker, so there is nowhere for readers to find a layer'
      : sharing ? 'Seed these edits from this tab as a layer, and add it to the link'
      : 'Turn peers on to publish: a layer is served from this tab';
  }

  // Fetches the linked layers, in the link's order, as peers supply them.
  let loading = Promise.resolve();
  function loadLinked() {
    loading = loading.then(loadWaiting);
    return loading;
  }
  async function loadWaiting() {
    for (const layer of linked.filter(layer => layer.state === 'waiting')) {
      try {
        const late = new Promise((_, no) => setTimeout(() => no(new Error('no peer')), LAYER_WAIT));
        late.catch(() => {});
        layer.engine = await Promise.race([Engine.open(optionsFor(JSON.parse(readPointer(JSON.stringify(inherit(base, layer.named)))))), late]);
        const rows = await Promise.race([layer.engine.read('rows.parquet'), late]);
        try { layer.about = aboutOf(JSON.parse(new TextDecoder().decode(await layer.engine.read('layer.json')))); } catch {}
        layer.items = library.addLayer(rows);
        layer.state = 'on';
        await applyLayers();
      } catch (e) {
        layer.state = /peers are off/.test(e.message) ? 'off' : 'lost';
      }
      showLayers();
      search();
    }
  }
  // What a layer says of itself. It is somebody else's text: only these, as text.
  const aboutOf = told => Object.fromEntries(['title', 'author', 'created']
    .filter(name => typeof told?.[name] === 'string').map(name => [name, told[name].slice(0, 200)]));

  // Publishes the pending edits from this tab: a small snapshot of their
  // own, which this tab seeds, laid over the index as one more linked layer.
  async function publish() {
    $('publish').disabled = true;
    said('Publishing…');
    try {
      const rows = library.pendingRows();
      const about = aboutOf({
        title: $('layer-title').value.trim(),
        author: $('layer-author').value.trim(),
        created: new Date().toISOString(),
      });
      const told = { ptl_layer: 1, ...about, base: pointer.id, items: library.pendingCount() };
      const seeder = await Engine.publish(
        { name: about.title || 'layer', trackers: options.trackers, iceServers: options.iceServers, cache: options.cache, peers: sharing },
        [['layer.json', new TextEncoder().encode(JSON.stringify(told, null, 2) + '\n')], ['rows.parquet', rows]],
      );
      // Only what is the layer's own: the rest it has from the index.
      const named = { id: seeder.id(), seq: Math.floor(Date.now() / 1000), name: about.title || 'layer' };
      const items = library.addLayer(rows);
      library.discard();
      ops = [];
      remember();
      linked.push({ named, id: seeder.id(), state: 'on', about, items, engine: seeder });
      off.delete(PENDING);
      await applyLayers();
      syncLink();
      $('layer-title').value = '';
      said(`Published ${count(items, 'item')} as a layer of ${size(rows.length)}. The link and the JSON now include it: copy either to share it. Readers get the layer from this tab, and from each other, while one of you has the page open.`);
    } catch (e) {
      said(`Publishing failed: ${e.message}`);
    }
    showLayers();
    search();
  }

  // The pending edits as a patch file: what `ptl layer` takes, for
  // whoever seeds the index to add as its next layer.
  function save() {
    const header = {
      ptl_patch: 1,
      base: pointer.id,
      ...aboutOf({ title: $('layer-title').value.trim(), author: $('layer-author').value.trim(), created: new Date().toISOString() }),
    };
    const text = [header, ...ops].map(line => JSON.stringify(line)).join('\n') + '\n';
    const address = URL.createObjectURL(new Blob([text], { type: 'application/jsonl' }));
    el('a', { href: address, download: `${(header.title || 'edits').replace(/[^\w-]+/g, '-')}.patch.jsonl` }).click();
    setTimeout(() => URL.revokeObjectURL(address), 1000);
    window.saved = text;
  }

  const lacking = missing(descriptor);
  // Edits from before a reload.
  try {
    for (const op of JSON.parse(localStorage.getItem(slot) ?? '[]')) {
      await library.edit(JSON.stringify(op));
      ops.push(op);
    }
  } catch (e) { said(`Edits kept from before couldn't be brought back: ${e.message}`); }
  showLayers();
  if (off.size) await applyLayers();

  let typing;
  $('q').oninput = () => {
    clearTimeout(typing);
    limit = PAGE;
    typing = setTimeout(search, 120);
  };
  $('more').onclick = () => { limit += PAGE; search(); };
  $('peers').onchange = () => share($('peers').checked);
  // Closing the tab without turning peers off: say goodbye all the same.
  addEventListener('pagehide', () => { if (sharing) share(false); });
  $('publish').onclick = publish;
  $('save').onclick = save;
  $('discard').onclick = () => {
    library.discard();
    ops = [];
    remember();
    off.delete(PENDING);
    said('');
    showLayers();
    search();
  };
  $('share').onclick = async () => {
    syncLink();
    try {
      await navigator.clipboard.writeText(location.href);
      $('share').textContent = 'Copied';
    } catch { $('share').textContent = 'Copy it from the address bar'; }
    setTimeout(() => { $('share').textContent = 'Copy link'; }, 2000);
  };
  $('share-json').onclick = async () => {
    try {
      await navigator.clipboard.writeText(JSON.stringify(current(), null, 2));
      $('share-json').textContent = 'Copied';
    } catch { $('share-json').textContent = "The clipboard can't be written"; }
    setTimeout(() => { $('share-json').textContent = 'Copy JSON'; }, 2000);
  };
  // Back to the empty page, to paste another library.
  $('clear').onclick = () => {
    const query = new URLSearchParams(location.search);
    query.delete('library');
    location.href = `${location.pathname}${query.size ? `?${query}` : ''}#`;
    location.reload();
  };
  // A different link pasted into this tab.
  addEventListener('hashchange', () => {
    const now = readLink(location.hash, location.search);
    if (JSON.stringify(now.library) !== JSON.stringify(current())) return location.reload();
    if (now.q !== $('q').value.trim()) page.search(now.q);
  });

  $('opener').hidden = true;
  $('index').hidden = false;
  $('sharing').hidden = false;
  share(sharing);
  $('q').value = link.q;
  $('q').focus();
  Object.assign(window, { engine, library, descriptor, pane, linked, share, current });
  await search();
  window.ready = true;
  await loadLinked();
  window.layered = true;
}

start().catch(e => {
  $('about').textContent = `Something went wrong: ${e.message}`;
  $('about').classList.add('bad');
  throw e;
});
