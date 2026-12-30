//! The dev commands. `cargo xtask <name>`; the Nix shell has each under its
//! bare name.
//!
//!   dist                    build the page into dist/
//!   dev <index> [pointer]   dist, then serve it with the index folder at
//!                           http://127.0.0.1:8787/ (and print the link that
//!                           opens the pointer file, if one is given)
//!   check                   formatting, lints and tests
//!
//! `dev` serves with peerquet's own server, from the checkout beside this
//! one.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

const ADDRESS: &str = "127.0.0.1:8787";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn peerquet() -> PathBuf {
    root().join("../peerquet")
}

fn cargo(args: &[&str]) -> Result<()> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(cargo)
        .args(args)
        .current_dir(root())
        .status()?;
    if !status.success() {
        bail!("cargo {} failed", args.join(" "));
    }
    Ok(())
}

fn copy_all(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_all(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// The wasm module and its JS glue in dist/pkg/, the page beside them, and
/// peerquet-ui's scripts in dist/peerquet-ui/.
fn dist() -> Result<()> {
    cargo(&[
        "build",
        "--package",
        "ptl-web",
        "--target",
        "wasm32-unknown-unknown",
        "--release",
    ])?;
    let dist = root().join("dist");
    let wasm = root().join("target/wasm32-unknown-unknown/release/ptl_web.wasm");
    let mut bindgen = wasm_bindgen_cli_support::Bindgen::new();
    bindgen
        .input_path(&wasm)
        .web(true)?
        .out_name("ptl")
        .generate(dist.join("pkg"))?;
    copy_all(&root().join("web"), &dist)?;
    // peerquet's ui/ scripts, built: from PEERQUET_UI if it is set (a Nix
    // build's output), else from the checkout beside this one.
    let ui = std::env::var_os("PEERQUET_UI")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("../peerquet/ui/dist"));
    if !ui.join("index.js").exists() {
        bail!(
            "{} has no built peerquet-ui: run `tsc` in ../peerquet/ui, or set PEERQUET_UI",
            ui.display()
        );
    }
    copy_all(&ui, &dist.join("peerquet-ui"))?;
    let size = std::fs::metadata(dist.join("pkg/ptl_bg.wasm"))?.len();
    println!(
        "dist/ ready; the wasm module is {:.1} MB",
        size as f64 / 1048576.0
    );
    Ok(())
}

/// Base64 in the URL alphabet, unpadded: how a pointer rides in a link.
fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, &b| n << 8 | b as u32) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

fn dev(index: &str, pointer: Option<&str>) -> Result<()> {
    // Paths are the caller's, relative to where they ran the command.
    let index = std::fs::canonicalize(index).with_context(|| index.to_string())?;
    dist()?;
    if let Some(pointer) = pointer {
        let text = std::fs::read_to_string(pointer).with_context(|| pointer.to_string())?;
        println!(
            "http://{ADDRESS}/#library={}",
            base64url(text.trim().as_bytes())
        );
    }
    let manifest = peerquet().join("Cargo.toml");
    let dist = root().join("dist");
    cargo(&[
        "run",
        "--quiet",
        "--manifest-path",
        manifest.to_str().context("a path that is not UTF-8")?,
        "--package",
        "peerquet-cli",
        "--",
        "serve",
        "--site",
        dist.to_str().context("a path that is not UTF-8")?,
        "--data",
        index.to_str().context("a path that is not UTF-8")?,
        "--listen",
        ADDRESS,
    ])
}

fn check() -> Result<()> {
    cargo(&["fmt", "--all", "--check"])?;
    cargo(&[
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ])?;
    cargo(&["test", "--workspace"])
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["dist"] => dist(),
        ["dev", index] => dev(index, None),
        ["dev", index, pointer] => dev(index, Some(pointer)),
        ["check"] => check(),
        _ => bail!("usage: cargo xtask <dist | dev <index folder> [pointer file] | check>"),
    }
}
