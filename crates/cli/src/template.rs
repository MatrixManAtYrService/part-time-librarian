//! A library's template: the git repository that describes that kind of
//! library, which the library's JSON names as
//!
//! ```json
//! "template": { "repo": "https://host/owner/part-time-library-radio", "commit": "<40 hex digits>" }
//! ```
//!
//! At the repository's root, by convention:
//!
//! - `library.json`: the shape of the index (its title, key and columns)
//! - `ONBOARDING.md`: what someone, or an agent, should know before working
//!   on a library of this kind
//! - `plugins/`: commands for this kind of library
//!
//! Fetching a template runs nothing from it: the files are checked out and
//! looked at, no more. The commit is named in full, so the same JSON always
//! gets the same files.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};
use ptl_core::descriptor::Descriptor;
use serde_json::Value;

pub const DESCRIPTOR: &str = "library.json";
pub const ONBOARDING: &str = "ONBOARDING.md";
pub const PLUGINS: &str = "plugins";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    pub repo: String,
    pub commit: String,
}

/// What a fetched template holds.
#[derive(Debug)]
pub struct Found {
    pub dir: PathBuf,
    pub descriptor: Option<Descriptor>,
    pub onboarding: Option<PathBuf>,
    pub plugins: Vec<String>,
}

fn base64url(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut held) = (0u32, 0u32);
    for c in text.trim_end_matches('=').bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    Some(out)
}

fn object(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text)
        .ok()
        .filter(Value::is_object)
}

/// A library's JSON from what was given: a file holding it, the JSON
/// itself, a link with it in `library=`, or the encoded object alone. The
/// same things the page takes.
pub fn read_library(given: &str) -> Result<Value> {
    let path = Path::new(given);
    let text = if path.is_file() {
        std::fs::read_to_string(path).with_context(|| format!("reading {given}"))?
    } else {
        given.to_string()
    };
    let text = text.trim();
    if text.starts_with('{') {
        return object(text).ok_or_else(|| anyhow!("that is not a JSON object"));
    }
    let encoded = match text.split_once("library=") {
        Some((_, rest)) => rest.split(['&', '#']).next().unwrap_or(""),
        None => text,
    };
    base64url(encoded)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| object(&text))
        .ok_or_else(|| anyhow!("that is neither a library's JSON, a file of it, nor a link to one"))
}

/// The template a library names, if it names one.
pub fn template_of(library: &Value) -> Result<Option<Template>> {
    let Some(named) = library.get("template") else {
        return Ok(None);
    };
    let text = |key: &str| {
        named
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| anyhow!("the template has no \"{key}\""))
    };
    Ok(Some(Template {
        repo: text("repo")?,
        commit: text("commit")?,
    }))
}

/// Refuses a template that git should not be handed. The JSON may come from
/// anyone, so: a full commit id, and an https address with nothing in it
/// that git could take for an option or for another way of fetching.
/// `local` also lets a folder on this machine through.
pub fn check(template: &Template, local: bool) -> Result<()> {
    let commit = &template.commit;
    let hex = commit
        .bytes()
        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c));
    if !(hex && (commit.len() == 40 || commit.len() == 64)) {
        bail!(
            "the template's commit must be a full commit id (40 hex digits), not a branch or a short id"
        );
    }
    let repo = &template.repo;
    if local && Path::new(repo).is_absolute() && Path::new(repo).is_dir() {
        return Ok(());
    }
    let address =
        url::Url::parse(repo).map_err(|_| anyhow!("the template's repo is not an address"))?;
    if address.scheme() != "https" {
        bail!(
            "the template's repo must be an https address, not {}:",
            address.scheme()
        );
    }
    if address.host_str().is_none()
        || !address.username().is_empty()
        || address.password().is_some()
    {
        bail!("the template's repo must name a host, and no user or password");
    }
    Ok(())
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .current_dir(dir)
        // Nothing from the repository is run, nothing asks for a password,
        // and a link in it is checked out as a file, not followed.
        .args([
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.symlinks=false",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "submodule.recurse=false",
            "-c",
            "advice.detachedHead=false",
        ])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .output()
        .context("running git (is it installed?)")?;
    if !out.status.success() {
        bail!(
            "git {}: {}",
            args[0],
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Where templates are kept when no folder is given.
pub fn cache() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .ok_or_else(|| anyhow!("no home folder to keep templates in: say where with --into"))?;
    Ok(base.join("ptl").join("templates"))
}

/// Gets the template's files at its commit into `dir` (made if missing),
/// unless they are there already. Runs nothing from them.
pub fn fetch(template: &Template, dir: &Path, local: bool) -> Result<()> {
    check(template, local)?;
    if dir.join(".git").exists() {
        if git(dir, &["rev-parse", "HEAD"]).ok().as_deref() == Some(template.commit.as_str()) {
            return Ok(());
        }
        bail!("{} holds something else already", dir.display());
    }
    std::fs::create_dir_all(dir)?;
    if std::fs::read_dir(dir)?.next().is_some() {
        bail!("{} is not empty", dir.display());
    }
    git(dir, &["init", "--quiet"])?;
    git(dir, &["remote", "add", "origin", "--", &template.repo])?;
    git(
        dir,
        &[
            "fetch",
            "--quiet",
            "--depth",
            "1",
            "--no-tags",
            "origin",
            &template.commit,
        ],
    )?;
    git(dir, &["checkout", "--quiet", "--detach", "FETCH_HEAD"])?;
    let head = git(dir, &["rev-parse", "HEAD"])?;
    if head != template.commit {
        bail!("asked for commit {} and got {head}", template.commit);
    }
    Ok(())
}

/// What is in a template's folder. Reads; runs nothing.
pub fn look(dir: &Path) -> Result<Found> {
    let plain = |path: &Path| path.symlink_metadata().is_ok_and(|m| m.is_file());
    let descriptor = dir.join(DESCRIPTOR);
    let descriptor = if plain(&descriptor) {
        let text = std::fs::read_to_string(&descriptor)?;
        Some(
            Descriptor::from_json(&text)
                .map_err(|e| anyhow!("the template's {DESCRIPTOR}: {e}"))?,
        )
    } else {
        None
    };
    let onboarding = Some(dir.join(ONBOARDING)).filter(|path| plain(path));
    let mut plugins = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir.join(PLUGINS)) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with('.') {
                plugins.push(name);
            }
        }
    }
    plugins.sort();
    Ok(Found {
        dir: dir.to_path_buf(),
        descriptor,
        onboarding,
        plugins,
    })
}
