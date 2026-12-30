//! The browser build: peerquet's engine and the index code, as one wasm
//! module. The engine's JS face (`Engine`, `readPointer`, `clearCache`) is
//! peerquet's own; this adds `Library`, an index open in an engine's
//! snapshot, with layers from elsewhere and edits not yet published laid
//! over it.
//!
//! ```js
//! const engine = await Engine.open({ id, bases, trackers });
//! const library = new Library(engine);
//! const descriptor = JSON.parse(await library.open());
//! const hits = JSON.parse(await library.search('jazz fm', 30));
//! library.addLayer(bytes);                        // a layer file from another snapshot
//! await library.edit('{"key":"k","set":{"note":"checked"}}');
//! const file = library.pendingRows();             // the edits, as a layer file
//! await library.layers(new Uint8Array([0]));      // the first delta layer off
//! ```
//!
//! Layers are numbered as a hit's `layer` gives them: the snapshot's own
//! (0 is the base), then the added ones, then the pending edits.

use std::cell::RefCell;
use std::rc::Rc;

use datafusion::execution::object_store::ObjectStoreUrl;
use datafusion::prelude::SessionContext;
use object_store::ObjectStoreExt;
use object_store::path::Path;
use peerquet_web::{Engine, ROOT};
use ptl_core::descriptor::{self, Descriptor};
use ptl_core::files::{Delta, read_delta, write_delta};
use ptl_core::index::Index;
use ptl_core::patch::{Op, Patch};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

fn js_err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

struct Open {
    /// The snapshot's own layers, those that are switched on.
    layered: Rc<Index>,
    /// Layers added from elsewhere, oldest first.
    extras: Vec<Vec<Delta>>,
    /// Edits not yet published, one per item.
    pending: Vec<Delta>,
    /// A flag per layer after the base, in the order they are numbered.
    /// Missing ones are on.
    enabled: Vec<bool>,
    /// Everything that is on, laid together: what a search sees. Replaced
    /// whole on a change, so a search under way keeps what it started with.
    current: Rc<Index>,
}

impl Open {
    fn own(&self) -> usize {
        self.layered.descriptor().layers.len()
    }

    fn on(&self, layer: usize) -> bool {
        self.enabled.get(layer - 1).copied().unwrap_or(true)
    }

    /// The layers laid together; `pending` says whether to count the
    /// pending edits even if they are switched off.
    fn compose(&self, pending: bool) -> Index {
        let own = self.own();
        let mut index = (*self.layered).clone();
        for (n, deltas) in self.extras.iter().enumerate() {
            if self.on(own + n) {
                index.apply(own + n, deltas.clone());
            }
        }
        let last = own + self.extras.len();
        if !self.pending.is_empty() && (pending || self.on(last)) {
            index.apply(last, self.pending.clone());
        }
        index
    }

    fn refresh(&mut self) {
        self.current = Rc::new(self.compose(false));
    }
}

#[wasm_bindgen]
pub struct Library {
    ctx: SessionContext,
    open: RefCell<Option<Open>>,
}

#[wasm_bindgen]
impl Library {
    /// An index in `engine`'s snapshot, not yet opened. The engine goes on
    /// being the page's to use.
    #[wasm_bindgen(constructor)]
    pub fn new(engine: &Engine) -> Library {
        Library {
            ctx: engine.context().clone(),
            open: RefCell::new(None),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut Open) -> R) -> Result<R, JsError> {
        let mut open = self.open.borrow_mut();
        let open = open
            .as_mut()
            .ok_or_else(|| JsError::new("the index is not open"))?;
        Ok(f(open))
    }

    /// Reads the snapshot's `library.json` and opens the index it
    /// describes, with every layer on. Returns the descriptor, as JSON.
    pub async fn open(&self) -> Result<String, JsError> {
        let url = ObjectStoreUrl::parse(ROOT).map_err(js_err)?;
        let store = self.ctx.runtime_env().object_store(&url).map_err(js_err)?;
        let found = store
            .get(&Path::from(descriptor::PATH))
            .await
            .map_err(|e| js_err(format!("this snapshot has no {}: {e}", descriptor::PATH)))?;
        let bytes = found.bytes().await.map_err(js_err)?;
        let text = std::str::from_utf8(&bytes).map_err(js_err)?;
        let descriptor = Descriptor::from_json(text).map_err(js_err)?;
        let index = Index::open(self.ctx.clone(), &format!("{ROOT}/"), descriptor, &[])
            .await
            .map_err(js_err)?;
        let text = serde_json::to_string(index.descriptor()).map_err(js_err)?;
        let layered = Rc::new(index);
        *self.open.borrow_mut() = Some(Open {
            current: layered.clone(),
            layered,
            extras: Vec::new(),
            pending: Vec::new(),
            enabled: Vec::new(),
        });
        Ok(text)
    }

    /// Chooses which layers count: a byte per layer after the base, in
    /// the order they are numbered, zero for off. Missing ones are on.
    pub async fn layers(&self, enabled: Vec<u8>) -> Result<(), JsError> {
        let enabled: Vec<bool> = enabled.iter().map(|&on| on != 0).collect();
        let (layered, own) = self.with(|open| (open.layered.clone(), open.own()))?;
        let theirs = &enabled[..enabled.len().min(own - 1)];
        let layered = layered.with_layers(theirs).await.map_err(js_err)?;
        self.with(|open| {
            open.layered = Rc::new(layered);
            open.enabled = enabled;
            open.refresh();
        })
    }

    /// Lays a layer from elsewhere over the index: the contents of its
    /// rows file. Returns how many items it changes.
    #[wasm_bindgen(js_name = addLayer)]
    pub fn add_layer(&self, rows: Vec<u8>) -> Result<u32, JsError> {
        let deltas = read_delta(rows.into()).map_err(js_err)?;
        let count = deltas.len() as u32;
        self.with(|open| {
            // The pending edits' flag stays the last one.
            let at = open.own() - 1 + open.extras.len();
            if at < open.enabled.len() {
                open.enabled.insert(at, true);
            }
            open.extras.push(deltas);
            open.refresh();
        })?;
        Ok(count)
    }

    /// Makes one edit, a line of a patch file as JSON, and keeps it with
    /// the pending edits. Returns `{ item, conflicts }`: the item as it now
    /// stands (null if removed), and where the edit's `was` disagreed with
    /// the index.
    pub async fn edit(&self, op: String) -> Result<String, JsError> {
        let op: Op = serde_json::from_str(&op).map_err(js_err)?;
        let index = self.with(|open| open.compose(true))?;
        let patch = Patch {
            ops: vec![op],
            ..Patch::default()
        };
        let (deltas, conflicts) = index.resolve(&patch).await.map_err(js_err)?;
        let item = deltas.last().and_then(|delta| delta.data.clone());
        self.with(|open| {
            for delta in deltas {
                open.pending.retain(|earlier| earlier.key != delta.key);
                open.pending.push(delta);
            }
            open.refresh();
        })?;
        let answer = json!({ "item": item.map(Value::Object), "conflicts": conflicts });
        serde_json::to_string(&answer).map_err(js_err)
    }

    /// How many items the pending edits change.
    #[wasm_bindgen(js_name = pendingCount)]
    pub fn pending_count(&self) -> Result<u32, JsError> {
        self.with(|open| open.pending.len() as u32)
    }

    /// The pending edits as a layer's rows file, to publish or to add back
    /// with `addLayer`.
    #[wasm_bindgen(js_name = pendingRows)]
    pub fn pending_rows(&self) -> Result<Vec<u8>, JsError> {
        let pending = self.with(|open| open.pending.clone())?;
        write_delta(&pending).map_err(js_err)
    }

    /// Forgets the pending edits.
    pub fn discard(&self) -> Result<(), JsError> {
        self.with(|open| {
            open.pending.clear();
            open.refresh();
        })
    }

    /// The best `limit` items that have every word of `text`, as a JSON
    /// array of `{ key, item, score, layer }`; `layer` is the number of
    /// the layer the item's current version is in.
    pub async fn search(&self, text: String, limit: u32) -> Result<String, JsError> {
        let index = self.with(|open| open.current.clone())?;
        let hits = index.search(&text, limit as usize).await.map_err(js_err)?;
        let hits: Vec<Value> = hits
            .into_iter()
            .map(|hit| {
                json!({
                    "key": hit.key,
                    "item": Value::Object(hit.item),
                    "score": hit.score,
                    "layer": hit.layer,
                })
            })
            .collect();
        serde_json::to_string(&hits).map_err(js_err)
    }
}
