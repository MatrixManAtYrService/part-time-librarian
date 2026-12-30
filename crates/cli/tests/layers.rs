//! An index with a base and layers over it must answer as if the edits had
//! been made in place, whichever layers are switched on.

use std::path::PathBuf;

use ptl_cli::{add_layer, build, open};
use ptl_core::Item;
use ptl_core::descriptor::Descriptor;
use ptl_core::patch::Patch;
use serde_json::json;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ptl-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn descriptor() -> Descriptor {
    Descriptor::from_json(
        r#"{"ptl":1,"title":"Stations","key":"id","columns":[
            {"name":"name","search":3,"edit":true},{"name":"tags","search":2,"edit":true},{"name":"url"}]}"#,
    )
    .unwrap()
}

fn station(id: &str, name: &str, tags: &str) -> Item {
    json!({"id": id, "name": name, "tags": tags, "url": format!("http://{id}.example/")})
        .as_object()
        .unwrap()
        .clone()
}

/// 3,000 filler stations and a handful with words nothing else has.
fn items() -> Vec<Item> {
    let mut items: Vec<Item> = (0..3000)
        .map(|n| {
            station(
                &format!("s{n:05}"),
                &format!("Radio {n} FM"),
                if n % 3 == 0 { "pop,hits" } else { "talk" },
            )
        })
        .collect();
    items.push(station("jazz1", "Blue Note Jazz", "jazz,bebop"));
    items.push(station("jazz2", "Smooth Jazz Hour", "jazz,smooth"));
    items.push(station("jazz3", "Jazzmatazz", "hiphop"));
    items.push(station("dead1", "Zombie Wave", "darkwave"));
    items
}

async fn keys(dir: &std::path::Path, enabled: &[bool], query: &str) -> Vec<String> {
    let (index, _) = open(dir, enabled).await.unwrap();
    let mut keys: Vec<String> = index
        .search(query, 50)
        .await
        .unwrap()
        .into_iter()
        .map(|h| h.key)
        .collect();
    keys.sort();
    keys
}

fn patch(lines: &[&str]) -> Patch {
    Patch::parse(&format!(
        "{{\"ptl_patch\":1,\"title\":\"t\"}}\n{}",
        lines.join("\n")
    ))
    .unwrap()
}

#[tokio::test]
async fn layers_answer_as_if_the_edits_were_made_in_place() {
    let dir = scratch("layers");
    build(descriptor(), items(), &dir).unwrap();

    // The base alone.
    assert_eq!(keys(&dir, &[], "jazz ").await, ["jazz1", "jazz2"]);
    assert_eq!(keys(&dir, &[], "jazz").await, ["jazz1", "jazz2", "jazz3"]);
    assert_eq!(keys(&dir, &[], "smooth jazz").await, ["jazz2"]);
    assert_eq!(keys(&dir, &[], "zombie").await, ["dead1"]);
    assert!(keys(&dir, &[], "bebop smooth").await.is_empty());

    // Layer 1: retag one, remove one, add one, rename a filler station.
    let (_, conflicts) = add_layer(
        &dir,
        &patch(&[
            r#"{"key":"jazz2","set":{"tags":"lounge"},"was":{"tags":"jazz,smooth"}}"#,
            r#"{"key":"dead1","delete":true}"#,
            r#"{"key":"new1","set":{"name":"Late Night Jazz","tags":"jazz"}}"#,
            r#"{"key":"s00042","set":{"name":"Bebop Central"}}"#,
        ]),
    )
    .await
    .unwrap();
    assert!(conflicts.is_empty(), "{conflicts:?}");
    // jazz2 still has "jazz" in its name; its old tag words are gone.
    assert_eq!(keys(&dir, &[], "jazz ").await, ["jazz1", "jazz2", "new1"]);
    assert!(
        keys(&dir, &[], "smooth jazz ")
            .await
            .contains(&"jazz2".to_string())
    );
    assert_eq!(keys(&dir, &[], "lounge").await, ["jazz2"]);
    assert!(keys(&dir, &[], "zombie").await.is_empty());
    assert_eq!(keys(&dir, &[], "bebop").await, ["jazz1", "s00042"]);
    // Its old name no longer finds it, though the base's term index has it.
    assert!(
        !keys(&dir, &[], "radio 42 ")
            .await
            .contains(&"s00042".to_string())
    );

    // Layer 2, over layer 1: bring one back changed, edit an edit, remove an addition.
    let (_, conflicts) = add_layer(
        &dir,
        &patch(&[
            r#"{"key":"dead1","set":{"name":"Zombie Wave Reborn","tags":"darkwave"}}"#,
            r#"{"key":"jazz2","set":{"name":"Lounge Hour"},"was":{"tags":"jazz,smooth"}}"#,
            r#"{"key":"new1","delete":true}"#,
        ]),
    )
    .await
    .unwrap();
    // The second edit was made by someone who had not seen layer 1.
    assert_eq!(conflicts.len(), 1);
    assert!(conflicts[0].contains("jazz2") && conflicts[0].contains("lounge"));

    assert_eq!(keys(&dir, &[], "jazz ").await, ["jazz1"]);
    assert_eq!(keys(&dir, &[], "lounge").await, ["jazz2"]);
    assert_eq!(keys(&dir, &[], "zombie reborn").await, ["dead1"]);

    // Layer 2 switched off: exactly the answers from before it existed.
    assert_eq!(
        keys(&dir, &[true, false], "jazz ").await,
        ["jazz1", "jazz2", "new1"]
    );
    assert!(keys(&dir, &[true, false], "zombie").await.is_empty());
    // Layer 1 off, 2 on: 2's edits stand on the base.
    assert_eq!(keys(&dir, &[false, true], "jazz ").await, ["jazz1"]);
    assert_eq!(keys(&dir, &[false, true], "lounge").await, ["jazz2"]);
    assert_eq!(keys(&dir, &[false, true], "bebop").await, ["jazz1"]);
    assert_eq!(keys(&dir, &[false, true], "zombie").await, ["dead1"]);
    // Both off: the base again.
    assert_eq!(
        keys(&dir, &[false, false], "jazz ").await,
        ["jazz1", "jazz2"]
    );

    // Items come back whole, from whichever layer has them.
    let (index, _) = open(&dir, &[]).await.unwrap();
    let hit = &index.search("lounge hour", 5).await.unwrap()[0];
    assert_eq!((hit.key.as_str(), hit.layer), ("jazz2", 2));
    assert_eq!(hit.item["tags"], "lounge");
    assert_eq!(hit.item["url"], "http://jazz2.example/");
    assert_eq!(
        index.get("s00007").await.unwrap().unwrap()["name"],
        "Radio 7 FM"
    );
    assert_eq!(index.get("new1").await.unwrap(), None);
    assert_eq!(index.get("nothing").await.unwrap(), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn a_search_reads_a_small_part_of_a_large_base() {
    let dir = scratch("cost");
    // Each with an address that doesn't compress away, so that items are
    // about the size of real ones and results lie far apart in the file.
    let mut seed = 1u64;
    let mut items: Vec<Item> = (0..60_000)
        .map(|n| {
            let mut item = station(
                &format!("s{n:06}"),
                &format!("Station number {n} of the {} network", n % 977),
                "music,talk",
            );
            let address: String = (0..6)
                .map(|_| {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                    format!("{seed:016x}")
                })
                .collect();
            item.insert("url_stream".into(), format!("https://{address}/").into());
            item
        })
        .collect();
    items.push(station("needle", "Quetzalcoatl Broadcasting", "rare"));
    build(descriptor(), items, &dir).unwrap();
    let size: u64 = ["rows", "terms"]
        .iter()
        .map(|f| {
            std::fs::metadata(dir.join(format!("layers/0000/{f}.parquet")))
                .unwrap()
                .len()
        })
        .sum();

    let (index, reads) = open(&dir, &[]).await.unwrap();
    reads.take();
    let hits = index.search("quetzal", 10).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].key, "needle");
    let (requests, bytes) = reads.take();
    assert!(
        bytes < size / 10,
        "read {bytes} of {size} bytes in {requests} requests"
    );

    // A page of results longer than DataFusion will choose pages for in
    // one list: 62 stations have the word, scattered through the file.
    let hits = index.search("5 ", 50).await.unwrap();
    assert_eq!(hits.len(), 50);
    let (requests, bytes) = reads.take();
    assert!(
        bytes < size / 10,
        "read {bytes} of {size} bytes in {requests} requests"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
