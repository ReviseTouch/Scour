//! The workspace's dependency rule, checked: `AGENTS.md` states it and
//! `Cargo.toml` says it in a comment, and neither fails a build. Lives here
//! because `scourd` is where the layers are joined.

use std::collections::BTreeMap;
use std::process::Command;

/// Linked only by the service; a face that needs one is missing a request.
const SERVICE_ONLY: &[&str] = &[
    "scour-engine",
    "scour-index-native",
    "scour-source-fs",
    "scour-watch",
    "scour-mock",
];

/// Reached by the engine on the service's behalf; a face asks over the socket.
const BEHIND_THE_ENGINE: &[&str] = &[
    "scour-grep",
    "scour-dupes",
    "scour-export",
    "scour-zipcache",
];

const FACES: &[&str] = &[
    "scour",
    "scour-gui",
    "scour-tui",
    "scour-web",
    "scour-mcp",
    "scour-android",
];

/// Crates that know nothing of Scour, so another program could take them.
/// They may share seven: `scour-extract`, which reads containers,
/// `scour-flow`, the model of a document that flows (`serde` alone), which the
/// extractor's reader fills, `scour-formats`, the table of what is done with a
/// file by its extension, `scour-tags`, what a sound or a video says of
/// itself, `scour-mesh`, a 3D model's triangles, `scour-vector`, a
/// metafile written as SVG, and `scour-xps`, a fixed page written as SVG;
/// the last five depend on nothing of Scour's.
const LEAVES: &[&str] = &[
    "scour-archive",
    "scour-chart",
    "scour-clip",
    "scour-drag",
    "scour-doctext",
    "scour-device",
    "scour-dupes",
    "scour-explorer",
    "scour-extract",
    "scour-filetype",
    "scour-flow",
    "scour-formats",
    "scour-grep",
    "scour-hotkey",
    "scour-icon",
    "scour-launch",
    "scour-media",
    "scour-mesh",
    "scour-name",
    "scour-openers",
    "scour-places",
    "scour-preview",
    "scour-psd",
    "scour-sendto",
    "scour-settings",
    "scour-tags",
    "scour-textcache",
    "scour-thumbs",
    "scour-trash",
    "scour-update",
    "scour-vector",
    "scour-volumes",
    "scour-websearch",
    "scour-xps",
];
const LEAVES_MAY_USE: &[&str] = &[
    "scour-archive",
    "scour-extract",
    "scour-filetype",
    "scour-flow",
    "scour-formats",
    "scour-mesh",
    "scour-psd",
    "scour-tags",
    "scour-vector",
    "scour-xps",
];

/// The one door to what shows a file. It plays, runs plugins and draws, so
/// only a face links it, and it links nothing of Scour's but [`SHOWS`].
const DOOR: &str = "scour-show";

/// What shows a file, behind the door: `crates/preview`, but for the readers
/// of documents, which are the extractor's own.
const SHOWS: &[&str] = &[
    "scour-extract",
    "scour-filetype",
    "scour-flow",
    "scour-formats",
    "scour-media",
    "scour-mesh",
    "scour-preview",
    "scour-psd",
    "scour-tags",
    "scour-thumbs",
    "scour-vector",
    "scour-xps",
];

/// The faces that draw no picture, and so take from [`SHOWS`] without the
/// door, which would bring them every decoder: the terminal names the
/// service's answer and a file's type, the command prints the format table.
/// The phone shows files with Android's own decoders: it takes the format
/// table and the tags alone.
const WITHOUT_THE_DOOR: &[(&str, &str)] = &[
    ("scour", "scour-formats"),
    ("scour-android", "scour-formats"),
    ("scour-android", "scour-tags"),
    ("scour-tui", "scour-preview"),
    ("scour-tui", "scour-thumbs"),
];

/// Linked by one crate alone, and why.
const ONE_LINKS: &[(&str, &str, &str)] = &[
    (
        "scour-doctext",
        "scour-extractor",
        "a document is read in a process the service may kill",
    ),
    ("scour-media", DOOR, "the service plays nothing"),
];

/// Every workspace crate and the `scour-*` crates it links outside tests and
/// build scripts, on any target.
fn edges() -> BTreeMap<String, Vec<String>> {
    let out = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo metadata");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let mut edges = BTreeMap::new();
    for package in meta["packages"].as_array().unwrap() {
        let name = package["name"].as_str().unwrap().to_string();
        let linked = package["dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["kind"].is_null())
            .filter_map(|d| d["name"].as_str())
            .filter(|d| d.starts_with("scour"))
            .map(str::to_string)
            .collect();
        edges.insert(name, linked);
    }
    edges
}

#[test]
fn every_crate_keeps_to_its_layer() {
    let edges = edges();
    let mut broken = Vec::new();
    for (from, linked) in &edges {
        for to in linked {
            let why = if SERVICE_ONLY.contains(&to.as_str()) && from != "scourd" {
                Some("only the service names the engine, an index or a source")
            } else if FACES.contains(&from.as_str()) && BEHIND_THE_ENGINE.contains(&to.as_str()) {
                Some("a face asks the service; it does not read files itself")
            } else if LEAVES.contains(&from.as_str()) && !LEAVES_MAY_USE.contains(&to.as_str()) {
                Some("a leaf crate depends on nothing of Scour's")
            } else if to == "scourd" && from != "scour-android" {
                Some("the service runs in a face's process only on a phone")
            } else if to == DOOR && !FACES.contains(&from.as_str()) {
                Some("only a face plays a file or runs a plugin")
            } else if from == DOOR && !SHOWS.contains(&to.as_str()) {
                Some("the door knows a file and a machine, not Scour")
            } else if FACES.contains(&from.as_str())
                && SHOWS.contains(&to.as_str())
                && !WITHOUT_THE_DOOR.contains(&(from.as_str(), to.as_str()))
            {
                Some("a face takes what shows a file from scour-show")
            } else if let Some((_, _, why)) =
                ONE_LINKS.iter().find(|(of, by, _)| to == of && from != by)
            {
                Some(*why)
            } else if from == "scour-core" {
                Some("the contract depends on nothing")
            } else {
                None
            };
            if let Some(why) = why {
                broken.push(format!("{from} → {to}: {why}"));
            }
        }
    }
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

#[test]
fn the_lists_name_real_crates() {
    let edges = edges();
    for name in SERVICE_ONLY
        .iter()
        .chain(BEHIND_THE_ENGINE)
        .chain(FACES)
        .chain(LEAVES)
        .chain(SHOWS)
        .chain([&DOOR])
        .chain(ONE_LINKS.iter().flat_map(|(of, by, _)| [of, by]))
    {
        assert!(edges.contains_key(*name), "{name} is not in the workspace");
    }
    // An exception nobody uses any more is taken off the list.
    for (from, to) in WITHOUT_THE_DOOR {
        assert!(
            edges[*from].iter().any(|t| t == to),
            "{from} no longer links {to}"
        );
    }
}
