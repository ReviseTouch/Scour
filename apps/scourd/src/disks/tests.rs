use super::*;

/// [`super::plan`] anywhere but on a Mac, whichever this machine is.
fn plan(c: &Config, v: &[Volume], s: &Settings, later: &HashSet<String>) -> Plan {
    plan_for(false, c, v, s, later)
}

/// The home folder of whoever runs the tests: what the configuration's own
/// default is, so a source on it is not a person's choice.
fn home() -> PathBuf {
    std::env::home_dir().expect("an account has a home")
}

/// A full path on the drive the home folder is on, where paths have one.
fn at(path: &str) -> PathBuf {
    match home().components().next() {
        Some(std::path::Component::Prefix(drive)) => {
            let mut full = drive.as_os_str().to_owned();
            full.push(path);
            full.into()
        }
        _ => path.into(),
    }
}

/// The same as a volume and the settings spell it.
fn said(path: &str) -> String {
    scour_core::path::from_path(&at(path))
}

/// A Mac indexes the home folder and nothing more by itself: its disks are
/// shown, and each is chosen or asked about.
#[test]
fn a_mac_indexes_the_home_folder_and_shows_its_disks() {
    let home = home();
    let config = Config {
        sources: vec![SourceCfg {
            name: "home".into(),
            roots: vec![home.clone()],
            ..SourceCfg::default()
        }],
        ..Config::default()
    };
    let mac = [
        disk("uuid:data", "/", Kind::System),
        disk("uuid:usb", "/Volumes/Yedek", Kind::Removable),
    ];
    let none = HashSet::new();
    let p = plan_for(true, &config, &mac, &Settings::default(), &none);
    assert_eq!(names(&p), ["home"]);
    assert!(p.sources[0].skip.is_empty());
    assert_eq!(
        states(&p),
        [
            ("uuid:data", DiskState::Manual),
            ("uuid:usb", DiskState::Asking),
        ]
    );

    // The disk chosen: everything but the home folder, which keeps its rows,
    // and the disk that nobody answered for.
    let chosen = Settings {
        volumes_on: vec!["uuid:data".into()],
        ..Settings::default()
    };
    let p = plan_for(true, &config, &mac, &chosen, &none);
    assert_eq!(names(&p), ["home", "uuid:data"]);
    assert_eq!(p.sources[1].skip, [home, at("/Volumes/Yedek")]);
    // The same sources with no disk found at all.
    let p = plan_for(true, &config, &[], &Settings::default(), &none);
    assert_eq!(names(&p), ["home"]);
}

fn disk(id: &str, root: &str, kind: Kind) -> Volume {
    Volume {
        id: id.into(),
        roots: vec![said(root)],
        kind,
        ..Volume::default()
    }
}

fn machine() -> Vec<Volume> {
    vec![
        disk("uuid:sys", "/", Kind::System),
        disk("uuid:depo", "/mnt/depo", Kind::Fixed),
        disk("uuid:usb", "/run/media/u/Yedek", Kind::Removable),
        disk("net:nas:/x", "/srv/nas", Kind::Network),
    ]
}

fn states(p: &Plan) -> Vec<(&str, DiskState)> {
    p.disks
        .iter()
        .map(|d| (d.volume.id.as_str(), d.state))
        .collect()
}

fn names(p: &Plan) -> Vec<&str> {
    p.sources.iter().map(|p| p.source.name.as_str()).collect()
}

#[test]
fn with_nothing_written_the_built_in_disks_are_indexed_and_the_rest_asked() {
    let p = plan(
        &Config::default(),
        &machine(),
        &Settings::default(),
        &HashSet::new(),
    );
    assert_eq!(
        states(&p),
        [
            ("uuid:sys", DiskState::Auto),
            ("uuid:depo", DiskState::Auto),
            ("uuid:usb", DiskState::Asking),
            ("net:nas:/x", DiskState::Asking),
        ]
    );
    assert_eq!(names(&p), ["uuid:sys", "uuid:depo"]);
    assert_eq!(p.asking(), 2);
    // `/` leaves `/mnt/depo` to its own source, and the two waiting alone.
    assert_eq!(
        p.sources[0].skip,
        ["/mnt/depo", "/run/media/u/Yedek", "/srv/nas"].map(at)
    );
    assert!(p.sources[1].skip.is_empty());
}

#[test]
fn a_no_takes_a_disk_out_a_yes_puts_one_in_and_later_stops_the_asking() {
    let settings = Settings {
        volumes_off: vec!["uuid:depo".into()],
        volumes_on: vec!["uuid:usb".into()],
        ..Settings::default()
    };
    let later = HashSet::from(["net:nas:/x".to_string()]);
    let p = plan(&Config::default(), &machine(), &settings, &later);
    assert_eq!(
        states(&p),
        [
            ("uuid:sys", DiskState::Auto),
            ("uuid:depo", DiskState::Off),
            ("uuid:usb", DiskState::Chosen),
            ("net:nas:/x", DiskState::Later),
        ]
    );
    assert_eq!(names(&p), ["uuid:sys", "uuid:usb"]);
    assert_eq!(p.sources[1].source.kind, SourceKindCfg::Removable);
    // A disk left out or not yet answered for is not walked through `/`.
    assert_eq!(
        p.sources[0].skip,
        ["/run/media/u/Yedek", "/mnt/depo", "/srv/nas"].map(at)
    );
    assert_eq!(p.asking(), 0);
}

/// What was said for a kind of disk answers for every one of that kind
/// nobody answered for; an answer for the disk itself still wins.
#[test]
fn a_rule_for_plugged_in_and_network_disks_answers_for_them() {
    let settings = Settings {
        removable: "always".into(),
        network: "never".into(),
        ..Settings::default()
    };
    let p = plan(&Config::default(), &machine(), &settings, &HashSet::new());
    assert_eq!(
        states(&p),
        [
            ("uuid:sys", DiskState::Auto),
            ("uuid:depo", DiskState::Auto),
            ("uuid:usb", DiskState::Chosen),
            ("net:nas:/x", DiskState::Off),
        ]
    );
    assert_eq!(p.asking(), 0);
    let settings = Settings {
        removable: "always".into(),
        volumes_off: vec!["uuid:usb".into()],
        ..Settings::default()
    };
    let p = plan(&Config::default(), &machine(), &settings, &HashSet::new());
    assert!(states(&p).contains(&("uuid:usb", DiskState::Off)));
}

/// A disc is left out unless somebody said otherwise; asked, or always.
#[test]
fn a_disc_is_left_out_unless_chosen() {
    let mut volumes = machine();
    volumes.push(disk("uuid:dvd", "/run/media/u/FILM", Kind::Optical));
    let state = |optical: &str| {
        let settings = Settings {
            optical: optical.into(),
            ..Settings::default()
        };
        let p = plan(&Config::default(), &volumes, &settings, &HashSet::new());
        states(&p)
            .into_iter()
            .find(|(id, _)| *id == "uuid:dvd")
            .map(|(_, s)| s)
    };
    assert_eq!(state(""), Some(DiskState::Off));
    assert_eq!(state("never"), Some(DiskState::Off));
    assert_eq!(state("ask"), Some(DiskState::Asking));
    assert_eq!(state("always"), Some(DiskState::Chosen));
    // Whatever is said for plugged-in disks says nothing for a disc.
    let settings = Settings {
        removable: "always".into(),
        ..Settings::default()
    };
    let p = plan(&Config::default(), &volumes, &settings, &HashSet::new());
    assert!(states(&p).contains(&("uuid:dvd", DiskState::Off)));
}

/// A folder added from a face is a source of its own, unless an indexed
/// disk holds it already; and a relative path is not a folder.
#[test]
fn an_added_folder_is_indexed_unless_a_disk_already_is() {
    let settings = Settings {
        volumes_off: vec!["uuid:depo".into()],
        folders: vec![
            said("/mnt/depo/PROJELER"),
            said("/etc"),
            "relative/path".into(),
            said("/mnt/depo/PROJELER/inside"),
        ],
        ..Settings::default()
    };
    let p = plan(&Config::default(), &machine(), &settings, &HashSet::new());
    let added = folder_source(&said("/mnt/depo/PROJELER"));
    assert_eq!(names(&p), ["uuid:sys", added.as_str()]);
}

/// This machine's own configuration: written by hand, so it is what is
/// indexed, and the disks it does not name wait to be chosen.
#[test]
fn sources_written_by_hand_are_kept_and_built_in_disks_wait_to_be_chosen() {
    let config = Config {
        sources: vec![
            SourceCfg {
                name: "home".into(),
                roots: vec![at("/home/u")],
                ..SourceCfg::default()
            },
            SourceCfg {
                name: "depo".into(),
                roots: vec![at("/mnt/depo")],
                ..SourceCfg::default()
            },
        ],
        ..Config::default()
    };
    let p = plan(&config, &machine(), &Settings::default(), &HashSet::new());
    assert_eq!(states(&p)[0], ("uuid:sys", DiskState::Manual));
    assert_eq!(states(&p)[1], ("uuid:depo", DiskState::Configured));
    assert_eq!(names(&p), ["home", "depo"]);

    // Chosen after all: `/` joins, and leaves the written ones alone.
    let settings = Settings {
        volumes_on: vec!["uuid:sys".into()],
        ..Settings::default()
    };
    let p = plan(&config, &machine(), &settings, &HashSet::new());
    assert_eq!(names(&p), ["home", "depo", "uuid:sys"]);
    assert_eq!(
        p.sources[2].skip,
        ["/home/u", "/mnt/depo", "/run/media/u/Yedek", "/srv/nas"].map(at)
    );
}

/// One partition with everything on it, and nothing written: the home
/// folder is the old default source, apart, and `/` is the system's.
#[test]
fn the_home_folder_inside_the_system_disk_is_a_source_of_its_own() {
    let home = home();
    let config = Config {
        sources: vec![SourceCfg {
            name: "home".into(),
            roots: vec![home.clone()],
            ..SourceCfg::default()
        }],
        ..Config::default()
    };
    assert!(!config.sources_given(), "the default is not a choice");
    let p = plan(
        &config,
        &[disk("uuid:sys", "/", Kind::System)],
        &Settings::default(),
        &HashSet::new(),
    );
    assert_eq!(names(&p), ["home", "uuid:sys"]);
    assert!(!p.sources[0].system && p.sources[1].system);
    assert_eq!(p.sources[1].skip, [home]);

    // Taken out with its disk.
    let settings = Settings {
        volumes_off: vec!["uuid:sys".into()],
        ..Settings::default()
    };
    let p = plan(
        &config,
        &[disk("uuid:sys", "/", Kind::System)],
        &settings,
        &HashSet::new(),
    );
    assert!(p.sources.is_empty());
}

#[test]
fn with_no_disk_found_the_configurations_own_default_is_indexed() {
    let config = Config {
        sources: vec![SourceCfg {
            roots: vec!["/home/u".into()],
            ..SourceCfg::default()
        }],
        ..Config::default()
    };
    let p = plan(&config, &[], &Settings::default(), &HashSet::new());
    assert_eq!(p.sources.len(), config.sources.len());
    assert!(p.disks.is_empty());
}
