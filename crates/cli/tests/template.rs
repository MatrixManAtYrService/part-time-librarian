//! A library's JSON names a template; `ptl template` must get exactly the
//! commit named, from an address that is safe to hand to git, whichever
//! way the JSON arrives.

use std::path::{Path, PathBuf};
use std::process::Command;

use ptl_cli::template::{Template, check, fetch, look, read_library, template_of};
use serde_json::json;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ptl-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn named(repo: &str, commit: &str) -> Template {
    Template {
        repo: repo.into(),
        commit: commit.into(),
    }
}

#[test]
fn the_json_is_read_however_it_arrives() {
    let library = json!({"peerquet": 1, "id": "ab", "template": {"repo": "https://example.invalid/r", "commit": "c"}});
    let text = library.to_string();
    // base64url of the text, as the page writes it into a link.
    let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut encoded = String::new();
    for chunk in text.as_bytes().chunks(3) {
        let n = chunk.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            encoded.push(table[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    let file = scratch("json").join("library.json");
    std::fs::write(&file, &text).unwrap();
    for given in [
        text.clone(),
        encoded.clone(),
        format!("https://example.invalid/#library={encoded}&q=jazz+fm"),
        format!("https://example.invalid/?library={encoded}#q=x"),
        file.to_string_lossy().into_owned(),
    ] {
        assert_eq!(read_library(&given).unwrap(), library, "{given}");
    }
    assert!(read_library("not a library").is_err());
    let template = template_of(&library).unwrap().unwrap();
    assert_eq!(template, named("https://example.invalid/r", "c"));
    assert!(template_of(&json!({"id": "ab"})).unwrap().is_none());
}

#[test]
fn only_a_pinned_https_address_is_handed_to_git() {
    let commit = "0123456789abcdef0123456789abcdef01234567";
    assert!(check(&named("https://example.invalid/owner/repo", commit), false).is_ok());
    for repo in [
        "http://example.invalid/owner/repo",
        "ssh://git@example.invalid/owner/repo",
        "git@example.invalid:owner/repo",
        "ext::sh -c 'touch /tmp/x'",
        "--upload-pack=touch /tmp/x",
        "file:///etc",
        "/etc",
        "https://user:secret@example.invalid/owner/repo",
    ] {
        assert!(check(&named(repo, commit), false).is_err(), "{repo}");
    }
    for commit in ["main", "0123456", "HEAD", "--help", &commit.to_uppercase()] {
        assert!(
            check(&named("https://example.invalid/owner/repo", commit), false).is_err(),
            "{commit}"
        );
    }
    // A folder only when asked for.
    let here = std::env::temp_dir();
    assert!(check(&named(&here.to_string_lossy(), commit), false).is_err());
    assert!(check(&named(&here.to_string_lossy(), commit), true).is_ok());
}

#[test]
fn the_named_commit_is_what_is_fetched() {
    let origin = scratch("origin");
    if git(&origin, &["init", "--quiet"]).is_none() {
        eprintln!("git is not here: skipped");
        return;
    }
    std::fs::write(
        origin.join("library.json"),
        r#"{"ptl":1,"title":"Stations","key":"id","columns":[{"name":"name","search":3}]}"#,
    )
    .unwrap();
    std::fs::write(origin.join("ONBOARDING.md"), "first\n").unwrap();
    std::fs::create_dir(origin.join("plugins")).unwrap();
    std::fs::write(origin.join("plugins/play"), "#!/bin/sh\ntouch ran\n").unwrap();
    git(&origin, &["add", "-A"]).unwrap();
    git(&origin, &["commit", "--quiet", "-m", "one"]).unwrap();
    let first = git(&origin, &["rev-parse", "HEAD"]).unwrap();
    std::fs::write(origin.join("ONBOARDING.md"), "second\n").unwrap();
    git(&origin, &["commit", "--quiet", "-am", "two"]).unwrap();
    // A server lets a commit be asked for by its id; a folder must be told to.
    git(
        &origin,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    )
    .unwrap();

    let template = named(&origin.to_string_lossy(), &first);
    let dir = scratch("fetched");
    assert!(fetch(&template, &dir, false).is_err(), "a folder, unasked");
    fetch(&template, &dir, true).unwrap();
    let found = look(&dir).unwrap();
    assert_eq!(found.descriptor.unwrap().title, "Stations");
    assert_eq!(
        std::fs::read_to_string(found.onboarding.unwrap()).unwrap(),
        "first\n"
    );
    assert_eq!(found.plugins, ["play"]);
    assert!(!dir.join("ran").exists() && !dir.join("plugins/ran").exists());
    // Again: nothing to do. Another commit into the same folder: refused.
    fetch(&template, &dir, true).unwrap();
    let other = named(&origin.to_string_lossy(), &"0".repeat(40));
    assert!(fetch(&other, &dir, true).is_err());
}
