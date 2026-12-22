//! A place on the ground, as a flow: a GPS track (GPX, Garmin's TCX), a
//! Google Earth file (KML, KMZ), GeoJSON, a shapefile's shapes. Drawn on a
//! plain ground — no map is fetched — its tracks as lines, its areas
//! filled, its places as dots; then how long it is, how high it climbs,
//! when and how fast, and its places and features as a table.

use std::io::{Cursor, Read};

use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use scour_flow::{Align, Flow};

use crate::build::Builder;
use crate::canvas::{COLOURS, Canvas, GROUND};
use crate::facts::{Facts, duration, iso_seconds, listed, metres, utc};

const WIDTH: u32 = 960;
const EM: f32 = 13.0;
const MOST_POINTS: usize = 3_000_000;
const EARTH: f64 = 6_371_008.8;

#[derive(Clone, Copy, Default)]
struct P {
    x: f64,
    y: f64,
    ele: Option<f64>,
    time: Option<i64>,
}

#[derive(Default)]
struct Line {
    name: Option<String>,
    segs: Vec<Vec<P>>,
}

struct Mark {
    name: String,
    kind: &'static str,
    p: P,
}

#[derive(Default)]
struct Geo {
    kind: String,
    name: Option<String>,
    creator: Option<String>,
    lines: Vec<Line>,
    /// Each area's rings, its outline first.
    areas: Vec<Vec<Vec<P>>>,
    marks: Vec<Mark>,
    /// Coordinates in a projection's units, not degrees.
    planar: bool,
    /// GeoJSON's features: their properties' names and each one's values.
    table: Option<(Vec<String>, Vec<Vec<String>>)>,
    points: usize,
}

pub fn flow(bytes: &[u8], like: &str) -> Result<Flow, String> {
    let geo = match like {
        "gpx" | "kml" => xml(bytes)?,
        "kmz" => xml(&kml_in_zip(bytes)?)?,
        "geojson" => geojson(bytes)?,
        "shp" => shapefile(bytes)?,
        other => return Err(format!("{other} is not a place")),
    };
    if geo.points == 0 && geo.marks.is_empty() {
        return Err("no coordinates in it".into());
    }
    Ok(geo.draw())
}

/// The KML a KMZ holds: `doc.kml`, or the first one.
fn kml_in_zip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let name = (0..zip.len())
        .filter_map(|i| {
            zip.name_for_index(i)
                .and_then(Result::ok)
                .map(|n| n.to_string())
        })
        .filter(|n| n.to_ascii_lowercase().ends_with(".kml"))
        .min_by_key(|n| (n != "doc.kml", n.len()))
        .ok_or("no KML inside")?;
    let file = zip.by_name(&name).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    file.take(64 << 20)
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// GPX, TCX and KML, read as they stream: what an element is, by the ones
/// around it.
fn xml(bytes: &[u8]) -> Result<Geo, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut r = Reader::from_str(&text);
    r.config_mut().check_end_names = false;
    let mut g = Geo::default();
    let mut path: Vec<String> = Vec::new();
    let mut buf = String::new();
    // A KML placemark's name, and a TCX point's parts as they come.
    let mut placemark: Option<String> = None;
    let mut tcx = P::default();
    let mut tcx_has = (false, false);
    let mut gx_times: Vec<i64> = Vec::new();
    let mut gx_start = 0usize;
    loop {
        let e = match r.read_event() {
            Ok(e) => e,
            Err(_) if g.points > 0 => break,
            Err(e) => return Err(e.to_string()),
        };
        let start = matches!(e, Event::Start(_));
        match &e {
            Event::Start(t) | Event::Empty(t) => {
                let name = local(t.name().as_ref());
                let attr = |k: &str| {
                    t.attributes()
                        .with_checks(false)
                        .flatten()
                        .find(|a| local(a.key.as_ref()) == k)
                        .map(|a| a.value.to_string())
                };
                match name.as_str() {
                    "gpx" => {
                        g.kind = format!("GPX {}", attr("version").unwrap_or_default())
                            .trim()
                            .to_owned();
                        g.creator = attr("creator");
                    }
                    "TrainingCenterDatabase" => g.kind = "Garmin TCX".into(),
                    "kml" => g.kind = "KML".into(),
                    "trk" | "rte" | "Activity" | "Course" => {
                        g.lines.push(Line {
                            name: attr("Sport"),
                            segs: vec![Vec::new()],
                        });
                    }
                    "LineString" | "Track" if path.iter().any(|p| p == "Placemark") => {
                        g.lines.push(Line {
                            name: placemark.clone().filter(|n| !n.is_empty()),
                            segs: vec![Vec::new()],
                        });
                        gx_times.clear();
                        gx_start = 0;
                    }
                    "trkseg" | "Track" => {
                        if let Some(l) = g.lines.last_mut()
                            && l.segs.last().is_some_and(|s| !s.is_empty())
                        {
                            l.segs.push(Vec::new());
                        }
                    }
                    "trkpt" | "rtept" | "wpt" => {
                        let (Some(lat), Some(lon)) = (
                            attr("lat").and_then(|v| v.trim().parse().ok()),
                            attr("lon").and_then(|v| v.trim().parse().ok()),
                        ) else {
                            continue;
                        };
                        let p = P {
                            x: lon,
                            y: lat,
                            ..P::default()
                        };
                        if name == "wpt" {
                            g.marks.push(Mark {
                                name: String::new(),
                                kind: "Waypoint",
                                p,
                            });
                        } else {
                            g.push_point(p);
                        }
                    }
                    "Trackpoint" => {
                        tcx = P::default();
                        tcx_has = (false, false);
                    }
                    "Placemark" => placemark = Some(String::new()),
                    _ => {}
                }
                if start {
                    path.push(name);
                    buf.clear();
                }
            }
            Event::Text(t) => buf.push_str(&t.xml_content(XmlVersion::Implicit1_0)),
            Event::CData(t) => buf.push_str(&t.xml_content(XmlVersion::Implicit1_0)),
            Event::GeneralRef(gr) => {
                if let Ok(Some(c)) = gr.resolve_char_ref() {
                    buf.push(c);
                } else {
                    let n = gr.xml_content(XmlVersion::Implicit1_0);
                    buf.push_str(quick_xml::escape::resolve_predefined_entity(&n).unwrap_or(""));
                }
            }
            Event::End(_) => {
                let Some(name) = path.pop() else { continue };
                let parent = path.last().map(String::as_str).unwrap_or("");
                let text = std::mem::take(&mut buf);
                let t = text.trim();
                match (parent, name.as_str()) {
                    ("metadata" | "gpx" | "Document", "name") if g.name.is_none() => {
                        g.name = Some(t.to_owned());
                    }
                    ("trk" | "rte", "name") => {
                        if let Some(l) = g.lines.last_mut() {
                            l.name = Some(t.to_owned());
                        }
                    }
                    ("wpt", "name") => {
                        if let Some(m) = g.marks.last_mut() {
                            m.name = t.to_owned();
                        }
                    }
                    ("trkpt" | "rtept", "ele") => g.last_point(|p| p.ele = t.parse().ok()),
                    ("trkpt" | "rtept", "time") => g.last_point(|p| p.time = iso_seconds(t)),
                    ("wpt", "ele") => {
                        if let Some(m) = g.marks.last_mut() {
                            m.p.ele = t.parse().ok();
                        }
                    }
                    ("Position", "LatitudeDegrees") => {
                        tcx.y = t.parse().unwrap_or(0.0);
                        tcx_has.0 = true;
                    }
                    ("Position", "LongitudeDegrees") => {
                        tcx.x = t.parse().unwrap_or(0.0);
                        tcx_has.1 = true;
                    }
                    ("Trackpoint", "AltitudeMeters") => tcx.ele = t.parse().ok(),
                    ("Trackpoint", "Time") => tcx.time = iso_seconds(t),
                    (_, "Trackpoint") if tcx_has == (true, true) => g.push_point(tcx),
                    ("Placemark", "name") => placemark = Some(t.to_owned()),
                    (_, "Placemark") => placemark = None,
                    (_, "coordinates") => {
                        let pts = tuples(t);
                        match parent {
                            "Point" => {
                                if let Some(&p) = pts.first() {
                                    g.marks.push(Mark {
                                        name: placemark.clone().unwrap_or_default(),
                                        kind: "Place",
                                        p,
                                    });
                                }
                            }
                            "LinearRing" => {
                                let outer = path.iter().any(|p| p == "outerBoundaryIs");
                                if g.areas.is_empty() || outer {
                                    g.areas.push(Vec::new());
                                }
                                g.points += pts.len();
                                if let Some(a) = g.areas.last_mut() {
                                    a.push(pts);
                                }
                            }
                            _ => {
                                if g.lines.is_empty() {
                                    g.lines.push(Line::default());
                                }
                                for p in pts {
                                    g.push_point(p);
                                }
                            }
                        }
                    }
                    (_, "when") => {
                        if let Some(s) = iso_seconds(t) {
                            gx_times.push(s);
                        }
                    }
                    (_, "coord") => {
                        let v: Vec<f64> = t
                            .split_whitespace()
                            .filter_map(|n| n.parse().ok())
                            .collect();
                        if v.len() >= 2 {
                            let i = gx_start;
                            gx_start += 1;
                            g.push_point(P {
                                x: v[0],
                                y: v[1],
                                ele: v.get(2).copied(),
                                time: gx_times.get(i).copied(),
                            });
                        }
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if g.kind.is_empty() {
        return Err("not a track or a place file".into());
    }
    g.lines.retain(|l| l.segs.iter().any(|s| !s.is_empty()));
    Ok(g)
}

fn local(name: &str) -> String {
    name.rsplit_once(':').map_or(name, |(_, l)| l).to_owned()
}

/// KML's `lon,lat[,alt]` tuples.
fn tuples(t: &str) -> Vec<P> {
    t.split_whitespace()
        .filter_map(|tuple| {
            let mut v = tuple.split(',').map(|n| n.trim().parse::<f64>());
            let (x, y) = (v.next()?.ok()?, v.next()?.ok()?);
            Some(P {
                x,
                y,
                ele: v.next().and_then(Result::ok),
                time: None,
            })
        })
        .collect()
}

impl Geo {
    fn push_point(&mut self, p: P) {
        if self.points >= MOST_POINTS {
            return;
        }
        if self.lines.is_empty() {
            self.lines.push(Line::default());
        }
        let line = self.lines.last_mut().expect("one was just made");
        if line.segs.is_empty() {
            line.segs.push(Vec::new());
        }
        line.segs.last_mut().expect("one was just made").push(p);
        self.points += 1;
    }

    fn last_point(&mut self, f: impl FnOnce(&mut P)) {
        if let Some(p) = self
            .lines
            .last_mut()
            .and_then(|l| l.segs.last_mut())
            .and_then(|s| s.last_mut())
        {
            f(p);
        }
    }

    fn all(&self) -> impl Iterator<Item = &P> {
        self.lines
            .iter()
            .flat_map(|l| l.segs.iter().flatten())
            .chain(self.areas.iter().flatten().flatten())
            .chain(self.marks.iter().map(|m| &m.p))
    }

    fn draw(&self) -> Flow {
        let mut b = Builder::default();
        if let Some(n) = self.name.as_deref().filter(|n| !n.is_empty()) {
            b.heading(2);
            b.words(n, false);
            b.end_heading();
        }
        let length: f64 = if self.planar {
            0.0
        } else {
            self.lines.iter().map(line_length).sum()
        };
        let mut said = vec![self.kind.clone()];
        if length > 0.0 {
            said.push(metres(length));
        }
        let across = self.across();
        if let Some(a) = across {
            said.push(format!("{} across", metres(a)));
        }
        b.caption(&said.join(" · "));
        if let Some((png, w, h)) = self.picture() {
            b.picture(&png, Some((w as f32 / EM, h as f32 / EM)));
        }

        let mut f = Facts::default();
        f.put("Format", self.kind.clone());
        f.put("Made by", self.creator.clone().unwrap_or_default());
        let segs: usize = self.lines.iter().map(|l| l.segs.len()).sum();
        if !self.lines.is_empty() {
            f.put(
                "Lines",
                format!(
                    "{} · {} points",
                    scour_mesh::grouped(segs),
                    scour_mesh::grouped(
                        self.lines.iter().flat_map(|l| &l.segs).map(Vec::len).sum()
                    )
                ),
            );
        }
        if !self.areas.is_empty() {
            f.put("Areas", crate::facts::number(self.areas.len()));
        }
        if !self.marks.is_empty() {
            f.put("Places", crate::facts::number(self.marks.len()));
        }
        if length > 0.0 {
            f.put("Length", metres(length));
        }
        let eles: Vec<f64> = self
            .lines
            .iter()
            .flat_map(|l| l.segs.iter().flatten())
            .filter_map(|p| p.ele)
            .collect();
        if !eles.is_empty() {
            let lo = eles.iter().copied().fold(f64::MAX, f64::min);
            let hi = eles.iter().copied().fold(f64::MIN, f64::max);
            let (up, down) = self.climb();
            f.put(
                "Elevation",
                format!("{lo:.0}–{hi:.0} m · {up:.0} m up, {down:.0} m down"),
            );
        }
        let times: Vec<i64> = self
            .lines
            .iter()
            .flat_map(|l| l.segs.iter().flatten())
            .filter_map(|p| p.time)
            .collect();
        if let (Some(&first), Some(&last)) = (times.iter().min(), times.iter().max()) {
            f.put("Started", utc(first));
            f.put("Ended", utc(last));
            let secs = (last - first) as f64;
            if secs > 0.0 {
                f.put("Took", duration(secs));
                if length > 0.0 {
                    f.put("Average speed", format!("{:.1} km/h", length / secs * 3.6));
                }
            }
        }
        if let Some(c) = self.centre() {
            f.put("Centre", c);
        }
        if self.planar {
            f.put(
                "Coordinates",
                "in a projection's units, not degrees: drawn, not measured",
            );
        }
        f.draw(&mut b);

        if self.lines.len() > 1 && !self.planar {
            let rows: Vec<Vec<String>> = self
                .lines
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    vec![
                        l.name
                            .clone()
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| (i + 1).to_string()),
                        scour_mesh::grouped(l.segs.iter().map(Vec::len).sum()),
                        metres(line_length(l)),
                    ]
                })
                .collect();
            listed(
                &mut b,
                &["Line", "Points", "Length"],
                vec![Align::Left, Align::Right, Align::Right],
                &rows,
            );
        }
        if let Some((keys, rows)) = &self.table {
            let heads: Vec<&str> = keys.iter().map(String::as_str).collect();
            listed(&mut b, &heads, vec![Align::Left; heads.len()], rows);
        } else if !self.marks.is_empty() {
            let rows: Vec<Vec<String>> = self
                .marks
                .iter()
                .map(|m| {
                    vec![
                        m.name.clone(),
                        m.kind.to_owned(),
                        format!("{:.5}", m.p.y),
                        format!("{:.5}", m.p.x),
                        m.p.ele.map(|e| format!("{e:.0} m")).unwrap_or_default(),
                    ]
                })
                .collect();
            listed(
                &mut b,
                &["Name", "Kind", "Latitude", "Longitude", "Elevation"],
                vec![
                    Align::Left,
                    Align::Left,
                    Align::Right,
                    Align::Right,
                    Align::Right,
                ],
                &rows,
            );
        }
        b.finish()
    }

    fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let mut it = self.all().filter(|p| p.x.is_finite() && p.y.is_finite());
        let first = it.next()?;
        Some(
            it.fold((first.x, first.y, first.x, first.y), |(a, b, c, d), p| {
                (a.min(p.x), b.min(p.y), c.max(p.x), d.max(p.y))
            }),
        )
    }

    /// How far it reaches east to west, along its middle.
    fn across(&self) -> Option<f64> {
        if self.planar {
            return None;
        }
        let (x0, y0, x1, y1) = self.bounds()?;
        let mid = (y0 + y1) / 2.0;
        let d = haversine((x0, mid), (x1, mid)).max(haversine((x0, y0), (x0, y1)));
        (d > 0.0).then_some(d)
    }

    fn centre(&self) -> Option<String> {
        if self.planar {
            return None;
        }
        let (x0, y0, x1, y1) = self.bounds()?;
        let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        Some(format!(
            "{:.4}° {}, {:.4}° {}",
            y.abs(),
            if y >= 0.0 { "N" } else { "S" },
            x.abs(),
            if x >= 0.0 { "E" } else { "W" }
        ))
    }

    /// Metres climbed and descended, a change counted once it passes three.
    fn climb(&self) -> (f64, f64) {
        let (mut up, mut down) = (0.0, 0.0);
        for seg in self.lines.iter().flat_map(|l| &l.segs) {
            let mut anchor: Option<f64> = None;
            for e in seg.iter().filter_map(|p| p.ele) {
                match anchor {
                    None => anchor = Some(e),
                    Some(a) if (e - a).abs() >= 3.0 => {
                        if e > a {
                            up += e - a;
                        } else {
                            down += a - e;
                        }
                        anchor = Some(e);
                    }
                    _ => {}
                }
            }
        }
        (up, down)
    }

    /// The shapes on a plain ground, north up, east right, the ground's
    /// own proportions kept.
    fn picture(&self) -> Option<(Vec<u8>, u32, u32)> {
        let (x0, y0, x1, y1) = self.bounds()?;
        let k = if self.planar {
            1.0
        } else {
            ((y0 + y1) / 2.0).to_radians().cos().max(0.05)
        };
        let (w, h) = (((x1 - x0) * k).max(1e-9), (y1 - y0).max(1e-9));
        let pad = 18.0;
        let height = ((WIDTH as f64 - 2.0 * pad) * h / w + 2.0 * pad).clamp(220.0, 640.0) as u32;
        let scale = ((WIDTH as f64 - 2.0 * pad) / w).min((f64::from(height) - 2.0 * pad) / h);
        let (ox, oy) = (
            (f64::from(WIDTH) - w * scale) / 2.0,
            (f64::from(height) - h * scale) / 2.0,
        );
        let at = |p: &P| {
            (
                (ox + (p.x - x0) * k * scale) as f32,
                (oy + (y1 - p.y) * scale) as f32,
            )
        };
        let mut c = Canvas::new(WIDTH, height, GROUND);
        for (i, area) in self.areas.iter().enumerate() {
            let colour = COLOURS[i % COLOURS.len()];
            let rings: Vec<Vec<(f32, f32)>> =
                area.iter().map(|r| r.iter().map(at).collect()).collect();
            c.fill(&rings, colour, 0.22);
            for r in &rings {
                for (a, b2) in r.iter().zip(r.iter().skip(1)) {
                    c.line(*a, *b2, 1.2, colour, 0.9);
                }
            }
        }
        for (i, line) in self.lines.iter().enumerate() {
            let colour = COLOURS[i % COLOURS.len()];
            for seg in &line.segs {
                let mut last: Option<(f32, f32)> = None;
                for p in seg {
                    let q = at(p);
                    if let Some(l) = last {
                        if (q.0 - l.0).abs() + (q.1 - l.1).abs() < 0.6 {
                            continue;
                        }
                        c.line(l, q, 2.6, colour, 1.0);
                    }
                    last = Some(q);
                }
            }
        }
        // Where the first line starts and ends.
        if let Some(seg) = self.lines.first().and_then(|l| l.segs.first())
            && seg.len() > 1
        {
            let (s, e) = (at(&seg[0]), at(&seg[seg.len() - 1]));
            c.dot(s.0, s.1, 5.0, [0x1d, 0x1d, 0x1a], 1.0);
            c.dot(s.0, s.1, 3.5, [0x2c, 0xa0, 0x2c], 1.0);
            c.dot(e.0, e.1, 5.0, [0x1d, 0x1d, 0x1a], 1.0);
            c.dot(e.0, e.1, 3.5, [0xd6, 0x27, 0x28], 1.0);
        }
        for m in self.marks.iter().take(20_000) {
            let q = at(&m.p);
            c.dot(q.0, q.1, 4.0, [0x1d, 0x1d, 0x1a], 1.0);
            c.dot(q.0, q.1, 2.6, [0xff, 0x7f, 0x0e], 1.0);
        }
        Some((c.png().ok()?, WIDTH, height))
    }
}

fn line_length(l: &Line) -> f64 {
    l.segs
        .iter()
        .map(|s| {
            s.windows(2)
                .map(|w| haversine((w[0].x, w[0].y), (w[1].x, w[1].y)))
                .sum::<f64>()
        })
        .sum()
}

/// Metres between two points given as longitude and latitude.
fn haversine(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la1, la2) = (a.1.to_radians(), b.1.to_radians());
    let dla = la2 - la1;
    let dlo = (b.0 - a.0).to_radians();
    let h = (dla / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlo / 2.0).sin().powi(2);
    2.0 * EARTH * h.sqrt().min(1.0).asin()
}

/// GeoJSON: a collection of features, a feature, or a geometry alone.
fn geojson(bytes: &[u8]) -> Result<Geo, String> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut g = Geo {
        kind: "GeoJSON".into(),
        ..Geo::default()
    };
    g.name = v.get("name").and_then(|n| n.as_str()).map(str::to_owned);
    let features: Vec<&serde_json::Value> = match v.get("type").and_then(|t| t.as_str()) {
        Some("FeatureCollection") => v
            .get("features")
            .and_then(|f| f.as_array())
            .map(|a| a.iter().collect())
            .unwrap_or_default(),
        Some("Feature") => vec![&v],
        Some(_) => {
            geometry(&v, "", &mut g, 0);
            Vec::new()
        }
        None => return Err("not GeoJSON".into()),
    };
    let mut keys: Vec<String> = Vec::new();
    for f in &features {
        if let Some(p) = f.get("properties").and_then(|p| p.as_object()) {
            for k in p.keys() {
                if keys.len() < 8 && !keys.contains(k) {
                    keys.push(k.clone());
                }
            }
        }
    }
    let mut rows = Vec::new();
    for f in &features {
        let props = f.get("properties").and_then(|p| p.as_object());
        let name = props
            .and_then(|p| {
                ["name", "NAME", "Name", "title", "label"]
                    .iter()
                    .find_map(|k| p.get(*k).and_then(|v| v.as_str()))
            })
            .unwrap_or("")
            .to_owned();
        if let Some(geom) = f.get("geometry") {
            geometry(geom, &name, &mut g, 0);
        }
        if rows.len() < scour_flow::MOST_ROWS {
            let kind = f
                .get("geometry")
                .and_then(|g| g.get("type"))
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .to_owned();
            let mut row = vec![kind];
            row.extend(keys.iter().map(|k| match props.and_then(|p| p.get(k)) {
                Some(serde_json::Value::String(s)) => s.clone(),
                Some(serde_json::Value::Null) | None => String::new(),
                Some(other) => other.to_string(),
            }));
            rows.push(row);
        }
    }
    if !features.is_empty() {
        let mut heads = vec!["Geometry".to_owned()];
        heads.extend(keys);
        g.table = Some((heads, rows));
    }
    Ok(g)
}

fn geometry(v: &serde_json::Value, name: &str, g: &mut Geo, depth: usize) {
    if depth > 8 {
        return;
    }
    let point = |c: &serde_json::Value| -> Option<P> {
        let a = c.as_array()?;
        Some(P {
            x: a.first()?.as_f64()?,
            y: a.get(1)?.as_f64()?,
            ele: a.get(2).and_then(serde_json::Value::as_f64),
            time: None,
        })
    };
    let list = |c: &serde_json::Value| -> Vec<P> {
        c.as_array()
            .map(|a| a.iter().filter_map(point).collect())
            .unwrap_or_default()
    };
    let coords = v.get("coordinates").cloned().unwrap_or_default();
    let named = || (!name.is_empty()).then(|| name.to_owned());
    match v.get("type").and_then(|t| t.as_str()) {
        Some("Point") => {
            if let Some(p) = point(&coords) {
                g.marks.push(Mark {
                    name: name.to_owned(),
                    kind: "Point",
                    p,
                });
            }
        }
        Some("MultiPoint") => {
            for p in list(&coords) {
                g.marks.push(Mark {
                    name: name.to_owned(),
                    kind: "Point",
                    p,
                });
            }
        }
        Some("LineString") => {
            let pts = list(&coords);
            g.points += pts.len();
            g.lines.push(Line {
                name: named(),
                segs: vec![pts],
            });
        }
        Some("MultiLineString") => {
            let segs: Vec<Vec<P>> = coords
                .as_array()
                .map(|a| a.iter().map(list).collect())
                .unwrap_or_default();
            g.points += segs.iter().map(Vec::len).sum::<usize>();
            g.lines.push(Line {
                name: named(),
                segs,
            });
        }
        Some("Polygon") => {
            let rings: Vec<Vec<P>> = coords
                .as_array()
                .map(|a| a.iter().map(list).collect())
                .unwrap_or_default();
            g.points += rings.iter().map(Vec::len).sum::<usize>();
            g.areas.push(rings);
        }
        Some("MultiPolygon") => {
            for poly in coords.as_array().into_iter().flatten() {
                let rings: Vec<Vec<P>> = poly
                    .as_array()
                    .map(|a| a.iter().map(list).collect())
                    .unwrap_or_default();
                g.points += rings.iter().map(Vec::len).sum::<usize>();
                g.areas.push(rings);
            }
        }
        Some("GeometryCollection") => {
            for c in v
                .get("geometries")
                .and_then(|x| x.as_array())
                .into_iter()
                .flatten()
            {
                geometry(c, name, g, depth + 1);
            }
        }
        _ => {}
    }
    if g.marks.len() + g.points > MOST_POINTS {
        g.marks.truncate(MOST_POINTS);
    }
}

/// A shapefile's shapes: points, lines and polygons, with or without
/// heights; their names are in the `.dbf` beside it.
fn shapefile(b: &[u8]) -> Result<Geo, String> {
    let be = |at: usize| -> Option<i32> {
        Some(i32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
    };
    let le = |at: usize| -> Option<i32> {
        Some(i32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
    };
    let f64le = |at: usize| -> Option<f64> {
        Some(f64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
    };
    if be(0) != Some(9994) || le(28) != Some(1000) {
        return Err("not a shapefile".into());
    }
    let kind = le(32).unwrap_or(0);
    let mut g = Geo {
        kind: format!("Shapefile · {}", shape_kind(kind)),
        ..Geo::default()
    };
    let bbox = [f64le(36), f64le(44), f64le(52), f64le(60)];
    g.planar = bbox.iter().flatten().any(|v| v.abs() > 180.0 + 1e-9)
        || bbox[1].is_some_and(|y| y.abs() > 90.0)
        || bbox[3].is_some_and(|y| y.abs() > 90.0);
    let mut at = 100;
    while at + 12 <= b.len() && g.points < MOST_POINTS {
        let words = be(at + 4).unwrap_or(0).max(0) as usize;
        let rec = at + 8;
        let next = rec + words * 2;
        let t = le(rec).unwrap_or(0);
        match t {
            1 | 11 | 21 => {
                if let (Some(x), Some(y)) = (f64le(rec + 4), f64le(rec + 12)) {
                    g.marks.push(Mark {
                        name: String::new(),
                        kind: "Point",
                        p: P {
                            x,
                            y,
                            ..P::default()
                        },
                    });
                }
            }
            8 | 18 | 28 => {
                let n = le(rec + 36).unwrap_or(0).max(0) as usize;
                for i in 0..n.min(MOST_POINTS) {
                    if let (Some(x), Some(y)) = (f64le(rec + 40 + i * 16), f64le(rec + 48 + i * 16))
                    {
                        g.marks.push(Mark {
                            name: String::new(),
                            kind: "Point",
                            p: P {
                                x,
                                y,
                                ..P::default()
                            },
                        });
                    }
                }
            }
            3 | 5 | 13 | 15 | 23 | 25 => {
                let parts = le(rec + 36).unwrap_or(0).max(0) as usize;
                let count = le(rec + 40).unwrap_or(0).max(0) as usize;
                let starts: Vec<usize> = (0..parts.min(100_000))
                    .filter_map(|i| le(rec + 44 + i * 4).map(|v| v.max(0) as usize))
                    .collect();
                let pts_at = rec + 44 + parts * 4;
                let mut rings = Vec::new();
                for (i, &s) in starts.iter().enumerate() {
                    let e = starts.get(i + 1).copied().unwrap_or(count).min(count);
                    let ring: Vec<P> = (s..e)
                        .filter_map(|j| {
                            Some(P {
                                x: f64le(pts_at + j * 16)?,
                                y: f64le(pts_at + j * 16 + 8)?,
                                ..P::default()
                            })
                        })
                        .collect();
                    g.points += ring.len();
                    rings.push(ring);
                }
                if matches!(t, 5 | 15 | 25) {
                    g.areas.push(rings);
                } else {
                    g.lines.push(Line {
                        name: None,
                        segs: rings,
                    });
                }
            }
            _ => {}
        }
        if next <= at {
            break;
        }
        at = next;
    }
    Ok(g)
}

fn shape_kind(k: i32) -> &'static str {
    match k {
        1 | 11 | 21 => "points",
        8 | 18 | 28 => "groups of points",
        3 | 13 | 23 => "lines",
        5 | 15 | 25 => "polygons",
        31 => "patches",
        _ => "no shapes",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GPX: &str = r#"<?xml version="1.0"?>
<gpx version="1.1" creator="Test Watch" xmlns="http://www.topografix.com/GPX/1/1">
 <metadata><name>Sabah koşusu</name></metadata>
 <wpt lat="41.0" lon="29.0"><ele>10</ele><name>Çeşme</name></wpt>
 <trk><name>Run</name><trkseg>
  <trkpt lat="41.000" lon="29.000"><ele>10</ele><time>2024-05-01T06:00:00Z</time></trkpt>
  <trkpt lat="41.009" lon="29.000"><ele>30</ele><time>2024-05-01T06:05:00Z</time></trkpt>
  <trkpt lat="41.018" lon="29.000"><ele>20</ele><time>2024-05-01T06:10:00Z</time></trkpt>
 </trkseg></trk>
</gpx>"#;

    #[test]
    fn a_track_is_its_line_its_length_and_its_time() {
        let flow = flow(GPX.as_bytes(), "gpx").unwrap();
        let t = flow.text();
        assert!(t.contains("Sabah koşusu"), "{t}");
        assert!(t.contains("GPX 1.1"), "{t}");
        assert!(t.contains("Test Watch"), "{t}");
        // Two hundredths of a degree of latitude: two kilometres.
        assert!(t.contains("2.0 km"), "{t}");
        assert!(t.contains("10–30 m · 20 m up, 10 m down"), "{t}");
        assert!(t.contains("10 min 00 s"), "{t}");
        assert!(t.contains("12.0 km/h"), "{t}");
        assert!(t.contains("Çeşme"), "{t}");
        assert!(
            flow.blocks
                .iter()
                .any(|b| matches!(b, scour_flow::Block::Picture(_)))
        );
    }

    #[test]
    fn kml_places_lines_and_areas_are_read() {
        let kml = r#"<kml xmlns="http://www.opengis.net/kml/2.2"><Document><name>Gezi</name>
<Placemark><name>Kule</name><Point><coordinates>28.97,41.02,0</coordinates></Point></Placemark>
<Placemark><name>Yol</name><LineString><coordinates>28.97,41.02 28.98,41.03</coordinates></LineString></Placemark>
<Placemark><name>Park</name><Polygon><outerBoundaryIs><LinearRing><coordinates>
28.96,41.01 28.97,41.01 28.97,41.02 28.96,41.01</coordinates></LinearRing></outerBoundaryIs></Polygon></Placemark>
</Document></kml>"#;
        let flow = flow(kml.as_bytes(), "kml").unwrap();
        let t = flow.text();
        assert!(t.contains("Gezi"), "{t}");
        assert!(t.contains("Kule"), "{t}");
        assert!(t.contains("Areas"), "{t}");
        assert!(t.contains("41.02000"), "{t}");
    }

    #[test]
    fn geojson_features_are_drawn_and_tabled() {
        let j = r#"{"type":"FeatureCollection","features":[
{"type":"Feature","properties":{"name":"A","pop":12},"geometry":{"type":"Point","coordinates":[29,41]}},
{"type":"Feature","properties":{"name":"B"},"geometry":{"type":"LineString","coordinates":[[29,41],[29.1,41.1]]}}]}"#;
        let flow = flow(j.as_bytes(), "geojson").unwrap();
        let t = flow.text();
        assert!(t.contains("GeoJSON"), "{t}");
        assert!(t.contains("Geometry"), "{t}");
        assert!(t.contains("LineString"), "{t}");
        assert!(t.contains("12"), "{t}");
    }

    #[test]
    fn what_is_no_place_is_refused() {
        assert!(flow(b"<html></html>", "gpx").is_err());
        assert!(flow(b"{}", "geojson").is_err());
        assert!(
            flow(
                b"not a shapefile at all, not even close to 100 bytes",
                "shp"
            )
            .is_err()
        );
    }
}
