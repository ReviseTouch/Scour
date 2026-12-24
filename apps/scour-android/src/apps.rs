//! The applications a query names, as the strip and the grid draw them.

use crate::own::{Own, tags_asked};
use crate::text::Words;
use crate::{AppCell, AppRow, Letter};
use scour_apps::{App, Runs};
use scour_ui::apps::{Ask, Named, STRIP, ask_from_a_letter, fold, order_with};
use slint::{ModelRc, SharedString, VecModel};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::Path;

/// Where the tile that lists every application stands among the cells.
pub(crate) const ALL: i32 = -1;

/// What an application is for, asked of the system — which activities
/// answer an intent — and the words it is then found by besides its name:
/// `telefon` finds whatever dials, whatever it is called. In Turkish and
/// English, with and without the Turkish letters.
struct Role {
    action: &'static str,
    data: &'static str,
    category: &'static str,
    words: &'static [&'static str],
}

const MAIN: &str = "android.intent.action.MAIN";

const ROLES: &[Role] = &[
    Role {
        action: "android.intent.action.DIAL",
        data: "tel:",
        category: "",
        words: &["telefon", "ara", "arama", "phone", "dialer", "call"],
    },
    Role {
        action: MAIN,
        data: "",
        category: "android.intent.category.APP_MESSAGING",
        words: &["mesaj", "mesajlar", "sms", "messages"],
    },
    Role {
        action: "android.intent.action.SHOW_ALARMS",
        data: "",
        category: "",
        words: &[
            "saat",
            "alarm",
            "sayaç",
            "sayac",
            "zamanlayıcı",
            "zamanlayici",
            "clock",
            "timer",
        ],
    },
    Role {
        action: MAIN,
        data: "",
        category: "android.intent.category.APP_MARKET",
        words: &["mağaza", "magaza", "market", "store"],
    },
    Role {
        action: MAIN,
        data: "",
        category: "android.intent.category.APP_BROWSER",
        words: &["tarayıcı", "tarayici", "web", "internet", "browser"],
    },
    Role {
        action: MAIN,
        data: "",
        category: "android.intent.category.APP_EMAIL",
        words: &["posta", "eposta", "e-posta", "mail", "email"],
    },
    Role {
        action: MAIN,
        data: "",
        category: "android.intent.category.APP_CONTACTS",
        words: &["rehber", "kişiler", "kisiler", "contacts"],
    },
    Role {
        action: "android.media.action.STILL_IMAGE_CAMERA",
        data: "",
        category: "",
        words: &["kamera", "camera"],
    },
    Role {
        action: MAIN,
        data: "",
        category: "android.intent.category.APP_GALLERY",
        words: &["galeri", "fotoğraflar", "fotograflar", "gallery", "photos"],
    },
    Role {
        action: MAIN,
        data: "",
        category: "android.intent.category.APP_CALCULATOR",
        words: &["hesap makinesi", "calculator"],
    },
    Role {
        action: MAIN,
        data: "",
        category: "android.intent.category.APP_MAPS",
        words: &["harita", "haritalar", "navigasyon", "maps"],
    },
    Role {
        action: MAIN,
        data: "",
        category: "android.intent.category.APP_CALENDAR",
        words: &["takvim", "calendar"],
    },
    Role {
        action: MAIN,
        data: "",
        category: "android.intent.category.APP_MUSIC",
        words: &["müzik", "muzik", "music"],
    },
    Role {
        action: MAIN,
        data: "",
        category: "android.intent.category.APP_FILES",
        words: &["dosyalar", "files"],
    },
];

/// A role's word answering every typed word ranks below a name's own word
/// and above a word inside it.
const BY_ROLE: u32 = 60;
/// A loose name, its letters in order — `ffx` Firefox — is the last resort.
const LOOSE: u32 = 5;

/// The applications as the system lists them, and the role words each
/// answers to.
pub(crate) fn listed() -> (Vec<App>, HashMap<String, Vec<&'static str>>) {
    let started = std::time::Instant::now();
    let installed = scour_apps::installed();
    eprintln!(
        "scour: {} applications listed in {} ms",
        installed.len(),
        started.elapsed().as_millis()
    );
    let answered: Vec<(&'static [&'static str], Vec<String>)> = ROLES
        .iter()
        .map(|r| (r.words, answering(r.action, r.data, r.category)))
        .collect();
    let ids: Vec<&str> = installed.iter().map(|a| a.id.as_str()).collect();
    let roles = roles_of(&ids, &answered);
    (installed, roles)
}

#[cfg(target_os = "android")]
fn answering(action: &str, data: &str, category: &str) -> Vec<String> {
    scour_apps::answering(action, data, category)
}

#[cfg(not(target_os = "android"))]
fn answering(_: &str, _: &str, _: &str) -> Vec<String> {
    Vec::new()
}

/// The role words of each application, by its id: the entry that answered,
/// or — where what answered is not one the launcher lists, as the clock's
/// alarms are not — every entry of its package.
fn roles_of(
    ids: &[&str],
    answered: &[(&'static [&'static str], Vec<String>)],
) -> HashMap<String, Vec<&'static str>> {
    let package = |id: &str| id.split_once('/').map_or(id, |(p, _)| p).to_owned();
    let mut out: HashMap<String, Vec<&'static str>> = HashMap::new();
    for (words, answers) in answered {
        for answer in answers {
            let exact: Vec<&str> = ids.iter().copied().filter(|id| id == answer).collect();
            let chosen = if exact.is_empty() {
                let p = package(answer);
                ids.iter().copied().filter(|id| package(id) == p).collect()
            } else {
                exact
            };
            for id in chosen {
                let have = out.entry(id.to_owned()).or_default();
                for w in *words {
                    if !have.contains(w) {
                        have.push(w);
                    }
                }
            }
        }
    }
    out
}

/// How `words` name an application besides its names: by a role it plays,
/// or loosely, its letters in order. `None` when neither.
fn beside(words: &[String], name: &str, roles: &[&str]) -> Option<u32> {
    let letters: usize = words.iter().map(|w| w.chars().count()).sum();
    if letters < 2 {
        return None;
    }
    let pieces: Vec<String> = roles
        .iter()
        .flat_map(|r| r.split(|c: char| !c.is_alphanumeric()))
        .filter(|p| !p.is_empty())
        .map(fold)
        .collect();
    if words
        .iter()
        .all(|w| pieces.iter().any(|p| p.starts_with(w.as_str())))
    {
        return Some(BY_ROLE);
    }
    (letters >= 3 && loosely(&words.concat(), name)).then_some(LOOSE)
}

/// `typed`'s letters in `name` in order, the first beginning the name or one
/// of its words: `ffx` Firefox, `wtsp` WhatsApp — not `fx` in Netflix.
fn loosely(typed: &str, name: &str) -> bool {
    let name: Vec<char> = fold(name).chars().collect();
    let typed: Vec<char> = typed.chars().collect();
    let Some(&first) = typed.first() else {
        return false;
    };
    (0..name.len())
        .filter(|&i| name[i] == first && (i == 0 || !name[i - 1].is_alphanumeric()))
        .any(|i| {
            let mut rest = typed[1..].iter().peekable();
            for c in &name[i + 1..] {
                if rest.peek() == Some(&c) {
                    rest.next();
                }
            }
            rest.peek().is_none()
        })
}

pub(crate) struct Apps {
    pub installed: Vec<App>,
    /// The role words each application answers to, by its id.
    pub roles: HashMap<String, Vec<&'static str>>,
    /// What the person made of them: hidden, renamed, tagged, pinned.
    pub own: Own,
    /// When each package was first installed, in seconds; empty where the
    /// system does not say, and every application is then as old.
    pub since: HashMap<String, i64>,
    runs: Runs,
    icons: HashMap<String, Option<slint::Image>>,
    /// The notifications waiting, by package, as the listener last counted.
    pub bells: HashMap<String, u32>,
}

impl Apps {
    pub fn new(home: &Path) -> Apps {
        Apps {
            installed: Vec::new(),
            roles: HashMap::new(),
            own: Own::load(home),
            since: HashMap::new(),
            runs: Runs::open(&home.join("runs")),
            icons: HashMap::new(),
            bells: HashMap::new(),
        }
    }

    /// What `query` names, and whether it asked for applications alone: four
    /// on words from the first letter; on `app:` every one the words leave,
    /// in the order `sort` names, all of them; on `tag:` those tagged so;
    /// and while nothing is typed the pinned and then the history, the
    /// strip's last place being the tile that lists them all. A hidden one
    /// is never there; a renamed one goes by its new name, and its own still
    /// finds it.
    pub fn pick(
        &self,
        query: &str,
        now: i64,
        sort: &str,
        language: &str,
        history: &str,
    ) -> (bool, Vec<App>) {
        // `at[k]` is where the `k`th one seen stands in `installed`.
        let at: Vec<usize> = (0..self.installed.len())
            .filter(|&i| !self.own.is_hidden(&self.installed[i].id))
            .collect();
        let alsos: Vec<Vec<String>> = at
            .iter()
            .map(|&i| {
                let a = &self.installed[i];
                let mut also = a.also.clone();
                if self.own.names.contains_key(&a.id) {
                    also.push(a.name.clone());
                }
                also
            })
            .collect();
        let named: Vec<Named> = at
            .iter()
            .zip(&alsos)
            .map(|(&i, also)| {
                let a = &self.installed[i];
                let r = self.runs.get(&a.id).unwrap_or_default();
                Named {
                    name: self.name(a),
                    also,
                    count: r.count,
                    last: r.last,
                }
            })
            .collect();
        let seen = &at;
        let besides = |words: &[String]| {
            let words = words.to_vec();
            move |k: usize| {
                let app = &self.installed[seen[k]];
                let roles = self.roles.get(&app.id).map_or(&[][..], Vec::as_slice);
                beside(&words, self.name(app), roles)
            }
        };
        let (tags, rest) = tags_asked(query);
        let (only, picked) = if !tags.is_empty() {
            let tagged = |k: &usize| {
                self.own
                    .tags
                    .get(&self.installed[at[*k]].id)
                    .is_some_and(|have| tags.iter().all(|t| t.is_empty() || have.contains(t)))
            };
            let kept: Vec<usize> = if rest.is_empty() {
                (0..named.len()).filter(tagged).collect()
            } else {
                order_with(&rest, &named, now, usize::MAX, besides(&rest))
                    .into_iter()
                    .filter(tagged)
                    .collect()
            };
            (true, self.sorted(kept, sort, language, &at))
        } else {
            match ask_from_a_letter(query) {
                Ask::Above(words) => (
                    false,
                    order_with(&words, &named, now, STRIP, besides(&words)),
                ),
                Ask::Only(words) => (
                    true,
                    self.sorted(
                        order_with(&words, &named, now, usize::MAX, besides(&words)),
                        sort,
                        language,
                        &at,
                    ),
                ),
                Ask::No if query.trim().is_empty() => {
                    (false, self.history(&named, &at, now, history))
                }
                Ask::No => (false, Vec::new()),
            }
        };
        (
            only,
            picked
                .into_iter()
                .map(|k| {
                    let mut a = self.installed[at[k]].clone();
                    a.name = self.name(&a).to_owned();
                    a
                })
                .collect(),
        )
    }

    /// The name it is shown by: the one given, or its own.
    fn name<'a>(&'a self, a: &'a App) -> &'a str {
        self.own.names.get(&a.id).map_or(&a.name, String::as_str)
    }

    /// While nothing is typed: the pinned first, in the order pinned, then
    /// what the history names — by the last start, by how many, or by both
    /// as before — up to the strip's places but its last. An app kept out
    /// of the history is not in it, whatever it was counted before.
    fn history(&self, named: &[Named], at: &[usize], now: i64, mode: &str) -> Vec<usize> {
        let places = STRIP - 1;
        let mut out: Vec<usize> = self
            .own
            .pinned
            .iter()
            .filter_map(|id| at.iter().position(|&i| self.installed[i].id == *id))
            .take(places)
            .collect();
        let counted = |k: &usize| {
            named[*k].count > 0
                && !out.contains(k)
                && !self.own.is_unrecorded(&self.installed[at[*k]].id)
        };
        let mut rest: Vec<usize> = (0..named.len()).filter(counted).collect();
        match mode {
            "recent" => rest.sort_by_key(|&k| Reverse(named[k].last)),
            "frequent" => rest.sort_by_key(|&k| (Reverse(named[k].count), Reverse(named[k].last))),
            _ => {
                rest = order_with(&[], named, now, usize::MAX, |_| None)
                    .into_iter()
                    .filter(|k| rest.contains(k))
                    .collect();
            }
        }
        out.extend(rest);
        out.truncate(places);
        out
    }

    /// `picked` in the order `sort` names: by name in the reader's
    /// alphabet, or the newest installed first.
    fn sorted(
        &self,
        mut picked: Vec<usize>,
        sort: &str,
        language: &str,
        at: &[usize],
    ) -> Vec<usize> {
        let turkish = language == "tr";
        let name = |k: usize| alphabet(self.name(&self.installed[at[k]]), turkish);
        if sort == "installed" {
            picked.sort_by_cached_key(|&k| (Reverse(self.since(&self.installed[at[k]])), name(k)));
        } else {
            picked.sort_by_cached_key(|&k| name(k));
        }
        picked
    }

    /// When `app`'s package was first installed; 0 when not known.
    fn since(&self, app: &App) -> i64 {
        let package = app.id.split_once('/').map_or(app.id.as_str(), |(p, _)| p);
        self.since.get(package).copied().unwrap_or(0)
    }

    pub fn cell(&mut self, at: usize, app: &App) -> AppCell {
        let icon = self.icon(&app.icon);
        AppCell {
            at: at as i32,
            name: app.name.as_str().into(),
            letter: app
                .name
                .chars()
                .next()
                .map(|c| c.to_uppercase().collect::<String>())
                .unwrap_or_default()
                .into(),
            iconed: icon.is_some(),
            icon: icon.unwrap_or_default(),
            all: false,
            badge: self.badge(app),
        }
    }

    /// The count on `app`'s icon: none, a number, past 99 `99+`.
    pub fn badge(&self, app: &App) -> SharedString {
        let package = app.id.split_once('/').map_or(app.id.as_str(), |(p, _)| p);
        match self.bells.get(package) {
            None | Some(0) => SharedString::default(),
            Some(n) if *n > 99 => "99+".into(),
            Some(n) => n.to_string().into(),
        }
    }

    /// The strip's tile that lists every application: `app:` in a tap.
    pub fn all_cell(name: String) -> AppCell {
        AppCell {
            at: ALL,
            name: name.into(),
            letter: Default::default(),
            icon: Default::default(),
            iconed: false,
            all: true,
            badge: Default::default(),
        }
    }

    /// An icon drawn to a file, read once; a theme's name is not looked up
    /// here, and its application gets its letter.
    fn icon(&mut self, path: &str) -> Option<slint::Image> {
        if !path.starts_with('/') {
            return None;
        }
        self.icons
            .entry(path.to_owned())
            .or_insert_with(|| decoded(Path::new(path)))
            .clone()
    }

    /// The icons of `shown` kept, every other let go of: the hundred and
    /// fifty of a phone's whole list held 12 MiB after it was left, with
    /// four on the screen (heapprofd, 7 December).
    pub fn keep_icons_of(&mut self, shown: &[App]) {
        self.icons
            .retain(|path, _| shown.iter().any(|a| a.icon == *path));
    }

    /// The icon of the installed app `package` is: what an account it adds
    /// is drawn with.
    pub fn icon_of(&mut self, package: &str) -> Option<slint::Image> {
        let prefix = format!("{package}/");
        let path = self
            .installed
            .iter()
            .find(|a| a.id.starts_with(&prefix))?
            .icon
            .clone();
        self.icon(&path)
    }

    pub fn started(&mut self, app: &App, now: i64) {
        let _ = self.runs.record(&app.id, None, now);
    }

    /// The section each of `apps` stands in, in the order `sort` names: its
    /// first letter by name — Ç, Ğ, İ, Ö, Ş and Ü their own in Turkish, and
    /// what starts with no letter under `#` — or how long ago it was
    /// installed, newest first.
    pub fn heads(&self, apps: &[App], sort: &str, words: &Words, now: i64) -> Vec<String> {
        let turkish = words.language() == "tr";
        apps.iter()
            .map(|a| {
                if sort == "installed" {
                    words.get(ago(self.since(a), now))
                } else {
                    initial(&a.name, turkish)
                }
            })
            .collect()
    }
}

/// A head's height, a row of tiles' and the gap between any two: the grid's
/// own numbers in `phone.slint`, so where a section starts is counted here.
const HEAD: f32 = 30.0;
const ROW: f32 = 66.0;
const GAP: f32 = 4.0;

/// The grid in sections, each a head over rows of four, from the bottom up:
/// the first section at the bottom, under the thumb, and in each the first
/// row lowest, so a section's last row may be short. With `bar`, the
/// letters for the bar, each with how far above the grid's bottom its
/// section begins.
pub(crate) fn grid(cells: Vec<AppCell>, heads: &[String], bar: bool) -> (Vec<AppRow>, Vec<Letter>) {
    let mut rows = Vec::new();
    let mut letters = Vec::new();
    let mut below = 0.0;
    let mut i = 0;
    while i < cells.len() {
        let head = heads.get(i).cloned().unwrap_or_default();
        let end = (i..cells.len())
            .find(|&k| heads.get(k).cloned().unwrap_or_default() != head)
            .unwrap_or(cells.len());
        if bar {
            letters.push(Letter {
                text: head.as_str().into(),
                below,
            });
        }
        for chunk in cells[i..end].chunks(4) {
            rows.push(AppRow {
                cells: ModelRc::new(VecModel::from(chunk.to_vec())),
                head: Default::default(),
            });
            below += ROW + GAP;
        }
        if !head.is_empty() {
            rows.push(AppRow {
                cells: ModelRc::new(VecModel::from(Vec::new())),
                head: head.into(),
            });
            below += HEAD + GAP;
        }
        i = end;
    }
    rows.reverse();
    (rows, letters)
}

/// How long ago `since` was, as the install order's sections name it.
fn ago(since: i64, now: i64) -> &'static str {
    let days = (now - since) / 86_400;
    match days {
        _ if since <= 0 => "Earlier",
        ..7 => "Last 7 days",
        7..30 => "Last 30 days",
        30..365 => "Last year",
        _ => "Earlier",
    }
}

/// `query` with `app:` in front, the rest kept; or taken out where it
/// stands: the "+" page's row turns the listing on and off.
pub(crate) fn listing(query: &str) -> String {
    let mut out = String::new();
    let mut had = false;
    for t in scour_ui::lens::terms(query) {
        if t.field == Some("app") && !t.not {
            had = true;
            continue;
        }
        out.push(' ');
        out.push_str(&query[t.start..t.end]);
    }
    let rest = out.trim();
    match (had, rest.is_empty()) {
        (true, _) => format!("{rest} ").trim_start().to_owned(),
        (false, true) => "app: ".to_owned(),
        (false, false) => format!("app: {rest} "),
    }
}

/// A name as the reader's alphabet orders it, letter by letter. In Turkish
/// ç, ğ, ö, ş and ü come after their plain letter and ı before i, as the
/// alphabet has them; elsewhere a mark weighs nothing and `é` stands with
/// `e`. Digits before letters, the Latin letters before every other script.
fn alphabet(name: &str, turkish: bool) -> Vec<u32> {
    let mut key = Vec::with_capacity(name.len());
    for c in name.chars() {
        let lower = lowered(c, turkish);
        let (base, after) = match lower {
            'ç' if turkish => ('c', 1),
            'ğ' if turkish => ('g', 1),
            'ö' if turkish => ('o', 1),
            'ş' if turkish => ('s', 1),
            'ü' if turkish => ('u', 1),
            'ı' if turkish => ('h', 3),
            other => (plain(other), 0),
        };
        // Marks and spaces before digits, digits before letters: what
        // starts with no letter stays together, under `#`.
        key.push(if base.is_ascii_lowercase() {
            0x100 + (base as u32) * 4 + after
        } else if base.is_alphabetic() {
            0x1000 + base as u32
        } else if base.is_ascii_digit() {
            base as u32
        } else {
            (base as u32).min(0x2F)
        });
    }
    key
}

/// A letter in lower case as the reader's alphabet has it: the Turkish `I`
/// is `ı`.
fn lowered(c: char, turkish: bool) -> char {
    match c {
        'I' if turkish => 'ı',
        'İ' => 'i',
        _ => c.to_lowercase().next().unwrap_or(c),
    }
}

/// The section a name stands in by its first letter, as `alphabet` orders
/// it: Ç after C in Turkish and the two I's apart, `É` with `E` elsewhere;
/// `#` for a digit, a mark or nothing.
fn initial(name: &str, turkish: bool) -> String {
    let Some(first) = name.chars().next() else {
        return "#".to_owned();
    };
    let c = lowered(first, turkish);
    if !c.is_alphabetic() {
        return "#".to_owned();
    }
    match c {
        'ç' | 'ğ' | 'ö' | 'ş' | 'ü' if turkish => c.to_uppercase().collect(),
        'ı' if turkish => "I".to_owned(),
        _ => match plain(c) {
            'i' if turkish => "İ".to_owned(),
            p if p.is_ascii_lowercase() => p.to_ascii_uppercase().to_string(),
            _ => c.to_uppercase().collect(),
        },
    }
}

/// A Latin letter without its mark: the few a name on a phone carries.
fn plain(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' => 'e',
        'ğ' => 'g',
        'ì' | 'í' | 'î' | 'ï' | 'ı' => 'i',
        'ñ' | 'ń' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'ś' | 'š' | 'ş' => 's',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' => 'u',
        'ý' | 'ÿ' => 'y',
        'ž' | 'ź' | 'ż' => 'z',
        'ł' => 'l',
        _ => c,
    }
}

/// An icon's PNG read here rather than by `Image::load_from_path`, which
/// keeps each picture it loads in Slint's own cache for the life of the
/// process, and its texture with it. After the whole list was opened three
/// times and left, the POCO held 12 MB less (PSS 106.7 against 118.8:
/// malloc 6.5, GL 5); reading took as long, 26–41 ms for 152 icons either
/// way, as Slint's cache, smaller than the list, kept none of them for the
/// next opening (7 December).
fn decoded(path: &Path) -> Option<slint::Image> {
    use slint::{Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};
    let file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let px = buf.get(..info.buffer_size())?;
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => {
            let b = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(px, w, h);
            return Some(slint::Image::from_rgba8(b));
        }
        png::ColorType::Rgb => {
            let b = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(px, w, h);
            return Some(slint::Image::from_rgb8(b));
        }
        png::ColorType::GrayscaleAlpha => px
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[g, a]| [g, g, g, a])
            .collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    let b = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, w, h);
    Some(slint::Image::from_rgba8(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by(names: &[&str], turkish: bool) -> Vec<String> {
        let mut v: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        v.sort_by_cached_key(|n| alphabet(n, turkish));
        v
    }

    #[test]
    fn a_role_names_whatever_plays_it() {
        let ids = [
            "com.dialer/.Main",
            "com.dialer/.People",
            "com.clock/.Main",
            "org.browser/.Main",
        ];
        let answered: Vec<(&'static [&'static str], Vec<String>)> = vec![
            // The dialler's own entry answered: the people's entry beside it
            // in the same package is not the phone.
            (&["telefon", "ara"], vec!["com.dialer/.Main".into()]),
            // The clock answered from a page the launcher does not list.
            (&["saat", "alarm"], vec!["com.clock/.Alarms".into()]),
            (&["tarayıcı", "web"], vec!["org.browser/.Main".into()]),
        ];
        let roles = roles_of(&ids, &answered);
        assert_eq!(roles["com.dialer/.Main"], ["telefon", "ara"]);
        assert!(!roles.contains_key("com.dialer/.People"));
        assert_eq!(roles["com.clock/.Main"], ["saat", "alarm"]);
        let w = |s: &str| s.split_whitespace().map(fold).collect::<Vec<_>>();
        assert_eq!(
            beside(&w("tele"), "Phone", &roles["com.dialer/.Main"]),
            Some(BY_ROLE)
        );
        assert_eq!(
            beside(&w("TARAY"), "Chrome", &roles["org.browser/.Main"]),
            Some(BY_ROLE)
        );
        assert_eq!(beside(&w("t"), "Phone", &roles["com.dialer/.Main"]), None);
        assert_eq!(
            beside(&w("rehber"), "Phone", &roles["com.dialer/.Main"]),
            None
        );
    }

    #[test]
    fn a_loose_name_keeps_its_letters_in_order() {
        assert!(loosely("ffx", "Firefox"));
        assert!(loosely("wtsp", "WhatsApp"));
        assert!(loosely("gmp", "Google Maps"));
        assert!(loosely("mps", "Google Maps"));
        assert!(!loosely("fx", "Netflix"));
        assert!(!loosely("xff", "Firefox"));
        assert_eq!(beside(&["ffx".into()], "Firefox", &[]), Some(LOOSE));
        assert_eq!(beside(&["fx".into()], "Firefox", &[]), None);
    }

    #[test]
    fn names_go_in_the_readers_alphabet() {
        let names = [
            "Zoom",
            "Çeviri",
            "Calendar",
            "Ödeme",
            "Opera",
            "İnstagram",
            "Ilık",
            "Haber",
            "2FA",
        ];
        assert_eq!(
            by(&names, true),
            [
                "2FA",
                "Calendar",
                "Çeviri",
                "Haber",
                "Ilık",
                "İnstagram",
                "Opera",
                "Ödeme",
                "Zoom"
            ]
        );
        // Elsewhere a mark weighs nothing: Ödeme stands with the o's.
        assert_eq!(
            by(&["Zoom", "Ödeme", "Opera", "Ocean"], false),
            ["Ocean", "Ödeme", "Opera", "Zoom"]
        );
    }

    #[test]
    fn a_letter_is_one_section_and_the_sections_go_in_order() {
        let names = [
            "Zoom",
            "Çeviri",
            "calendar",
            "Ödeme",
            "Opera",
            "İstanbul",
            "iScanner",
            "Instagram",
            "Ilık",
            "2FA",
            "(Beta)",
            "émile",
            "Edge",
            "Яндекс",
            "Şirket",
            "Sezi",
            "Ğ",
            "Üye",
        ];
        for turkish in [true, false] {
            let order = by(&names, turkish);
            let heads: Vec<String> = order.iter().map(|n| initial(n, turkish)).collect();
            let mut seen: Vec<&String> = Vec::new();
            for h in &heads {
                if seen.last() != Some(&h) {
                    assert!(!seen.contains(&h), "{h} twice in {heads:?}");
                    seen.push(h);
                }
            }
            if turkish {
                assert_eq!(
                    seen,
                    [
                        "#", "C", "Ç", "E", "Ğ", "I", "İ", "O", "Ö", "S", "Ş", "Ü", "Z", "Я"
                    ]
                );
            } else {
                assert_eq!(seen, ["#", "C", "E", "G", "I", "O", "S", "U", "Z", "Я"]);
            }
        }
    }

    #[test]
    fn a_letter_jumps_to_where_its_section_begins() {
        let cell = |at: i32| AppCell {
            at,
            name: Default::default(),
            letter: Default::default(),
            icon: Default::default(),
            iconed: false,
            all: false,
            badge: Default::default(),
        };
        let heads: Vec<String> = ["A", "A", "A", "A", "A", "B", "C", "C"]
            .iter()
            .map(|h| (*h).to_owned())
            .collect();
        let (rows, letters) = grid((0..8).map(cell).collect(), &heads, true);
        // From the top: C's head and row, B's, then A's head, its short
        // second row and its first, lowest.
        let shape: Vec<String> = rows
            .iter()
            .map(|r| {
                use slint::Model;
                if r.head.is_empty() {
                    r.cells.row_count().to_string()
                } else {
                    r.head.to_string()
                }
            })
            .collect();
        assert_eq!(shape, ["C", "2", "B", "1", "A", "1", "4"]);
        let at: Vec<(String, f32)> = letters
            .iter()
            .map(|l| (l.text.to_string(), l.below))
            .collect();
        assert_eq!(
            at,
            [
                ("A".to_owned(), 0.0),
                ("B".to_owned(), 2.0 * (ROW + GAP) + HEAD + GAP),
                ("C".to_owned(), 3.0 * (ROW + GAP) + 2.0 * (HEAD + GAP)),
            ]
        );
    }

    #[test]
    fn the_install_order_is_cut_by_how_long_ago() {
        let now = 1_000 * 86_400;
        assert_eq!(ago(now - 86_400, now), "Last 7 days");
        assert_eq!(ago(now - 10 * 86_400, now), "Last 30 days");
        assert_eq!(ago(now - 100 * 86_400, now), "Last year");
        assert_eq!(ago(now - 400 * 86_400, now), "Earlier");
        assert_eq!(ago(0, now), "Earlier");
    }

    #[test]
    fn the_plus_pages_row_puts_app_in_front_and_takes_it_out() {
        assert_eq!(listing(""), "app: ");
        assert_eq!(listing("whats"), "app: whats ");
        assert_eq!(listing("app: whats"), "whats ");
        assert_eq!(listing("app:"), "");
    }
}
