//! Indexes as folders on disk: building one, adding a layer to one, and
//! opening one to search. Reads go through the same store the browser
//! uses, so what a search costs here (bytes and requests) is what it costs
//! there.

pub mod template;

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, anyhow, bail};
use bytes::Bytes;
use datafusion::prelude::{SessionConfig, SessionContext};
use futures::FutureExt;
use futures::future::BoxFuture;
use peerquet_store::{RangeSource, RangeStore, SourceError};
use ptl_core::Item;
use ptl_core::descriptor::{self, Descriptor, Layer};
use ptl_core::files::{write_base, write_delta};
use ptl_core::index::Index;
use ptl_core::patch::Patch;

const ROOT: &str = "ptl://index/";

/// A folder as a source of byte ranges.
#[derive(Debug)]
struct Folder(PathBuf);

impl RangeSource for Folder {
    fn len(&self, path: &str) -> BoxFuture<'static, Result<Option<u64>, SourceError>> {
        let len = fs::metadata(self.0.join(path)).ok().map(|m| m.len());
        async move { Ok(len) }.boxed()
    }

    fn read(
        &self,
        path: &str,
        range: Range<u64>,
    ) -> BoxFuture<'static, Result<Bytes, SourceError>> {
        use std::io::{Read, Seek, SeekFrom};
        let path = self.0.join(path);
        async move {
            let mut file = fs::File::open(&path)?;
            file.seek(SeekFrom::Start(range.start))?;
            let mut bytes = vec![0; (range.end - range.start) as usize];
            file.read_exact(&mut bytes)?;
            Ok(bytes.into())
        }
        .boxed()
    }
}

/// How much has been read of an open index.
#[derive(Debug, Default)]
pub struct Reads {
    pub requests: AtomicU64,
    pub bytes: AtomicU64,
}

impl Reads {
    /// Requests and bytes since the last call.
    pub fn take(&self) -> (u64, u64) {
        (
            self.requests.swap(0, Ordering::Relaxed),
            self.bytes.swap(0, Ordering::Relaxed),
        )
    }
}

pub fn read_descriptor(dir: &Path) -> Result<Descriptor> {
    let path = dir.join(descriptor::PATH);
    let text = fs::read_to_string(&path).with_context(|| format!("{}", path.display()))?;
    Descriptor::from_json(&text).map_err(|e| anyhow!("{}: {e}", path.display()))
}

/// Opens the index in `dir`. `enabled` has a flag per delta layer; missing
/// ones count as on.
pub async fn open(dir: &Path, enabled: &[bool]) -> Result<(Index, Arc<Reads>)> {
    let descriptor = read_descriptor(dir)?;
    let reads: Arc<Reads> = Arc::default();
    let counted = reads.clone();
    let store =
        RangeStore::new(Arc::new(Folder(dir.to_path_buf()))).with_observer(Arc::new(move |e| {
            counted.requests.fetch_add(1, Ordering::Relaxed);
            counted
                .bytes
                .fetch_add(e.range.end - e.range.start, Ordering::Relaxed);
        }));
    // One partition, as in a browser tab.
    let config = SessionConfig::new().with_target_partitions(1);
    let ctx = SessionContext::new_with_config(config);
    ctx.register_object_store(&url::Url::parse(ROOT).unwrap(), Arc::new(store));
    let index = Index::open(ctx, ROOT, descriptor, enabled)
        .await
        .map_err(|e| anyhow!("{e}"))?;
    Ok((index, reads))
}

/// Items from a file with one JSON object per line.
pub fn read_items(path: &Path) -> Result<Vec<Item>> {
    let text = fs::read_to_string(path).with_context(|| format!("{}", path.display()))?;
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(n, line)| {
            serde_json::from_str(line)
                .with_context(|| format!("{}: line {}", path.display(), n + 1))
        })
        .collect()
}

/// Writes a new index of `items` into `out`: its base layer and descriptor.
/// `descriptor` says what the index is; any layers it lists are replaced.
pub fn build(mut descriptor: Descriptor, items: Vec<Item>, out: &Path) -> Result<(usize, usize)> {
    let base = write_base(&descriptor, items).map_err(|e| anyhow!("{e}"))?;
    let layer = out.join("layers/0000");
    fs::create_dir_all(&layer)?;
    fs::write(layer.join("rows.parquet"), &base.rows)?;
    fs::write(layer.join("terms.parquet"), &base.terms)?;
    descriptor.layers = vec![Layer {
        id: "0000".into(),
        rows: "layers/0000/rows.parquet".into(),
        terms: Some("layers/0000/terms.parquet".into()),
        ..Layer::default()
    }];
    fs::write(out.join(descriptor::PATH), descriptor.to_json())?;
    Ok((base.items, base.postings))
}

/// Adds a patch to the index in `dir` as its next layer. Returns the new
/// layer and where the patch disagreed with the index.
pub async fn add_layer(dir: &Path, patch: &Patch) -> Result<(Layer, Vec<String>)> {
    let (index, _) = open(dir, &[]).await?;
    let (deltas, conflicts) = index.resolve(patch).await.map_err(|e| anyhow!("{e}"))?;
    if deltas.is_empty() {
        bail!("the patch changes nothing");
    }
    let mut descriptor = index.descriptor().clone();
    let id = format!("{:04}", descriptor.layers.len());
    let rows = format!("layers/{id}/rows.parquet");
    fs::create_dir_all(dir.join("layers").join(&id))?;
    fs::write(
        dir.join(&rows),
        write_delta(&deltas).map_err(|e| anyhow!("{e}"))?,
    )?;
    let layer = Layer {
        id,
        rows,
        terms: None,
        title: patch.header.title.clone(),
        author: patch.header.author.clone(),
        note: patch.header.note.clone(),
        created: patch.header.created.clone(),
    };
    descriptor.layers.push(layer.clone());
    fs::write(dir.join(descriptor::PATH), descriptor.to_json())?;
    Ok((layer, conflicts))
}
