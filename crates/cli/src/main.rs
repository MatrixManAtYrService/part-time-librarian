//! `ptl build`: a new index from a descriptor and a file of items.
//! `ptl layer`: add a patch to an index as its next layer.
//! `ptl search`: search an index, and say what the search read.
//! `ptl template`: get the repository a library's JSON names as its
//! template, and say what is in it.

use std::path::PathBuf;

use anyhow::{Result, anyhow};
use clap::{Parser, Subcommand};
use ptl_core::descriptor::Descriptor;
use ptl_core::patch::Patch;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Make an index: its base layer and its library.json.
    Build {
        /// What the index is: its title, key column and columns (a
        /// library.json without layers).
        #[arg(long)]
        descriptor: PathBuf,
        /// The items, one JSON object per line.
        #[arg(long)]
        items: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Add a patch file to an index as its next layer.
    Layer { dir: PathBuf, patch: PathBuf },
    /// Search an index.
    Search {
        dir: PathBuf,
        query: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        /// Leave this delta layer out (1 is the first). Repeatable.
        #[arg(long = "without")]
        without: Vec<usize>,
    },
    /// Get a library's template: the git repository its JSON names, at the
    /// commit it names. Says what the template holds; runs nothing from it.
    Template {
        /// The library: a file of its JSON, the JSON, or a link to it.
        library: String,
        /// Where to put the template (default: a folder per commit under
        /// the cache folder).
        #[arg(long)]
        into: Option<PathBuf>,
        /// Let the template be a folder on this machine.
        #[arg(long)]
        allow_local: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        Cmd::Build {
            descriptor,
            items,
            out,
        } => {
            let text = std::fs::read_to_string(&descriptor)?;
            let descriptor = Descriptor::from_json(&text).map_err(|e| anyhow!("{e}"))?;
            let items = ptl_cli::read_items(&items)?;
            let (items, postings) = ptl_cli::build(descriptor, items, &out)?;
            println!("{items} items, {postings} postings");
        }
        Cmd::Layer { dir, patch } => {
            let text = std::fs::read_to_string(&patch)?;
            let patch = Patch::parse(&text).map_err(|e| anyhow!("{e}"))?;
            let (layer, conflicts) = ptl_cli::add_layer(&dir, &patch).await?;
            for conflict in &conflicts {
                eprintln!("note: {conflict}");
            }
            println!("layer {} added ({} edits)", layer.id, patch.ops.len());
        }
        Cmd::Search {
            dir,
            query,
            limit,
            without,
        } => {
            let layers = ptl_cli::read_descriptor(&dir)?.layers.len();
            let enabled: Vec<bool> = (1..layers).map(|n| !without.contains(&n)).collect();
            let (index, reads) = ptl_cli::open(&dir, &enabled).await?;
            let (requests, bytes) = reads.take();
            eprintln!("opened: {bytes} bytes in {requests} reads");
            let started = std::time::Instant::now();
            let hits = index
                .search(&query, limit)
                .await
                .map_err(|e| anyhow!("{e}"))?;
            for hit in &hits {
                println!(
                    "{}\t{}\t{}\t{}",
                    hit.score,
                    hit.layer,
                    hit.key,
                    serde_json::Value::Object(hit.item.clone())
                );
            }
            let (requests, bytes) = reads.take();
            eprintln!(
                "{} hits in {:?}: {bytes} bytes in {requests} reads",
                hits.len(),
                started.elapsed()
            );
        }
        Cmd::Template {
            library,
            into,
            allow_local,
        } => {
            use ptl_cli::template;
            let library = template::read_library(&library)?;
            let Some(named) = template::template_of(&library)? else {
                return Err(anyhow!("this library names no template"));
            };
            let dir = match into {
                Some(dir) => dir,
                None => template::cache()?.join(&named.commit),
            };
            // Shown before anything is fetched: the JSON may be anyone's.
            eprintln!("template {} at {}", named.repo, named.commit);
            template::fetch(&named, &dir, allow_local)?;
            let found = template::look(&dir)?;
            println!("{}", found.dir.display());
            match &found.descriptor {
                Some(d) => eprintln!(
                    "shape: \"{}\", keyed by {}, {} columns",
                    d.title,
                    d.key,
                    d.columns.len()
                ),
                None => eprintln!("shape: no {} at its root", template::DESCRIPTOR),
            }
            match &found.onboarding {
                Some(path) => eprintln!("onboarding: {}", path.display()),
                None => eprintln!("onboarding: none"),
            }
            if found.plugins.is_empty() {
                eprintln!("plugins: none");
            } else {
                eprintln!("plugins (not installed): {}", found.plugins.join(", "));
            }
        }
    }
    Ok(())
}
