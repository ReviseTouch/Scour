#!/usr/bin/env python3
"""Tanıtım çekimi için sahte ev: her şey burada üretilir, hiçbir gerçek dosya kullanılmaz.

    python3 ev-kur.py /var/tmp/st/alex
"""
import math, os, struct, subprocess, sys, zipfile, textwrap, random, shutil

H = sys.argv[1]
random.seed(7)


def d(*p):
    path = os.path.join(H, *p)
    os.makedirs(path, exist_ok=True)
    return path


def w(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(textwrap.dedent(text).lstrip("\n"))


def run(*a, **k):
    subprocess.run(a, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, **k)


for n in ["Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos", "Projects"]:
    d(n)
w(os.path.join(H, ".config/user-dirs.dirs"), """
    XDG_DESKTOP_DIR="$HOME/Desktop"
    XDG_DOCUMENTS_DIR="$HOME/Documents"
    XDG_DOWNLOAD_DIR="$HOME/Downloads"
    XDG_MUSIC_DIR="$HOME/Music"
    XDG_PICTURES_DIR="$HOME/Pictures"
    XDG_VIDEOS_DIR="$HOME/Videos"
""")

# ---------------------------------------------------------------- pictures
PAL = {
    "dawn": ("#1b1f3b", "#f26b5b", "#ffd08a", "#2a2f52", "#3c3f6b", "#565a8c"),
    "noon": ("#7ec8e3", "#bfe6f2", "#fff6d6", "#2f6f5e", "#3f8a70", "#5aa684"),
    "dusk": ("#2b1b3d", "#b0477a", "#ffb37a", "#1f1630", "#33224c", "#4a3168"),
    "night": ("#070b1c", "#14204a", "#e9ecff", "#0b1026", "#121a3a", "#1b2650"),
    "fall": ("#f3d9a4", "#f0a15c", "#fff3cf", "#6b2f1c", "#96421f", "#c1622a"),
    "ice": ("#dfeefa", "#a9cdee", "#ffffff", "#3b5a80", "#5c7ea6", "#88a8cb"),
}


def ridge(y, amp, seed, W=1920, H_=1080):
    r = random.Random(seed)
    ph = [r.uniform(0, 6.28) for _ in range(4)]
    pts = []
    for x in range(0, W + 40, 40):
        v = sum(math.sin(x / (300 / (i + 1)) + ph[i]) * amp / (i + 1.3) for i in range(4))
        pts.append(f"{x},{y + v:.0f}")
    return f"M0,{H_} L" + " L".join(pts) + f" L{W},{H_} Z"


def scene(name, seed, stars=False):
    a, b, sun, m1, m2, m3 = PAL[name]
    r = random.Random(seed)
    sx, sy = r.randint(500, 1400), r.randint(330, 520)
    st = ""
    if stars:
        st = "".join(
            f'<circle cx="{r.randint(0,1920)}" cy="{r.randint(0,620)}" r="{r.choice([1,1,1.5,2])}" fill="#fff" opacity="{r.uniform(.3,.9):.2f}"/>'
            for _ in range(240))
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1920 1080" width="1920" height="1080">
<defs><linearGradient id="s" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient>
<radialGradient id="g"><stop offset="0" stop-color="{sun}" stop-opacity=".55"/><stop offset="1" stop-color="{sun}" stop-opacity="0"/></radialGradient></defs>
<rect width="1920" height="1080" fill="url(#s)"/>{st}
<circle cx="{sx}" cy="{sy}" r="330" fill="url(#g)"/><circle cx="{sx}" cy="{sy}" r="92" fill="{sun}"/>
<path d="{ridge(640,150,seed)}" fill="{m3}"/><path d="{ridge(760,120,seed+1)}" fill="{m2}"/><path d="{ridge(900,90,seed+2)}" fill="{m1}"/>
</svg>"""


pics = d("Pictures", "Iceland 2026")
shots = [("dawn", 1), ("noon", 2), ("dusk", 3), ("night", 4), ("fall", 5), ("ice", 6), ("dusk", 9), ("dawn", 12),
         ("noon", 14), ("ice", 15), ("fall", 17), ("night", 21)]
svgs = d(".scratch")
for i, (n, s) in enumerate(shots):
    sv = os.path.join(svgs, f"{i}.svg")
    open(sv, "w").write(scene(n, s, stars=(n == "night")))
    png = os.path.join(svgs, f"{i}.png")
    run("rsvg-convert", sv, "-o", png)
    run("magick", png, "-quality", "88", os.path.join(pics, f"IMG_{4120 + i * 7}.jpg"))
run("magick", os.path.join(svgs, "3.png"), os.path.join(H, "Pictures", "wallpaper-night.png"))
run("magick", os.path.join(svgs, "2.png"), "-resize", "1600x900", os.path.join(H, "Pictures", "cover-dusk.webp"))

LOGO = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512">
<rect width="512" height="512" rx="112" fill="#14204a"/>
<path d="M256 96 L300 380 H212 Z" fill="#fff6d6"/><rect x="196" y="380" width="120" height="36" rx="8" fill="#f26b5b"/>
<path d="M256 150 L470 96 V204 Z" fill="#ffd08a" opacity=".55"/><circle cx="256" cy="150" r="26" fill="#ffd08a"/></svg>"""
open(os.path.join(H, "Pictures", "lighthouse-logo.svg"), "w").write(LOGO)
open(os.path.join(H, "Projects", "lighthouse-logo.svg"), "w").write(LOGO)
run("rsvg-convert", "-w", "256", os.path.join(H, "Pictures", "lighthouse-logo.svg"), "-o", os.path.join(H, "Pictures", "lighthouse-logo.png"))

# A layered PSD: two layers over a background.
run("magick", "(", os.path.join(svgs, "0.png"), "-resize", "1200x675", ")",
    "(", "-size", "1200x675", "xc:none", "-fill", "#fff6d6", "-font", "DejaVu-Sans-Bold", "-pointsize", "96",
    "-gravity", "center", "-annotate", "0", "LIGHTHOUSE", ")",
    "(", "-size", "1200x675", "xc:none", "-fill", "#f26b5b", "-draw", "rectangle 380,430 820,442", ")",
    os.path.join(H, "Pictures", "poster-final.psd"))

# ---------------------------------------------------------------- video, audio
run("ffmpeg", "-y", "-loop", "1", "-i", os.path.join(svgs, "0.png"), "-loop", "1", "-i", os.path.join(svgs, "2.png"),
    "-filter_complex",
    "[0]scale=1280:720,zoompan=z='1+0.0008*on':d=180:s=1280x720:fps=30[a];[1]scale=1280:720,zoompan=z='1.12-0.0006*on':d=180:s=1280x720:fps=30[b];[a][b]xfade=transition=fade:duration=2:offset=3[v]",
    "-map", "[v]", "-t", "8", "-pix_fmt", "yuv420p", "-c:v", "libx264", "-crf", "24",
    os.path.join(H, "Videos", "iceland-timelapse.mp4"))
run("ffmpeg", "-y", "-loop", "1", "-i", os.path.join(svgs, "5.png"), "-vf", "scale=1280:720,zoompan=z='1+0.001*on':d=150:s=1280x720:fps=30",
    "-t", "5", "-pix_fmt", "yuv420p", "-c:v", "libvpx-vp9", "-b:v", "600k", os.path.join(H, "Videos", "glacier-walk.webm"))
cover = os.path.join(svgs, "cover.jpg")
run("magick", os.path.join(svgs, "2.png"), "-gravity", "center", "-crop", "1080x1080+0+0", "-resize", "600x600", cover)
alb = d("Music", "Northern Lines - Harbour")
for i, (t, f) in enumerate([("Low Tide", 220), ("Harbour Lights", 277), ("Salt and Iron", 330), ("The Long Way Round", 196)]):
    run("ffmpeg", "-y", "-f", "lavfi", "-i", f"sine=frequency={f}:duration=24", "-i", cover, "-map", "0", "-map", "1",
        "-c:a", "libmp3lame", "-b:a", "128k", "-c:v", "copy", "-id3v2_version", "3", "-disposition:v", "attached_pic",
        "-metadata", f"title={t}", "-metadata", "artist=Northern Lines", "-metadata", "album=Harbour",
        "-metadata", f"track={i+1}", "-metadata", "date=2026", os.path.join(alb, f"{i+1:02d} {t}.mp3"))
run("ffmpeg", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=12", "-metadata", "title=Voice memo",
    os.path.join(H, "Music", "voice-memo-0412.flac"))

# ---------------------------------------------------------------- 3D
def torus_knot_stl(path, R=1.0, r=0.28, N=220, M=18):
    def c(t):
        return ((2 + math.cos(3 * t)) * math.cos(2 * t) * R / 2, (2 + math.cos(3 * t)) * math.sin(2 * t) * R / 2, math.sin(3 * t) * R / 2)
    rings = []
    for i in range(N):
        t = 2 * math.pi * i / N
        p = c(t); q = c(t + 1e-3)
        T = [q[k] - p[k] for k in range(3)]; l = math.sqrt(sum(x * x for x in T)); T = [x / l for x in T]
        up = (0, 0, 1)
        n = [T[1] * up[2] - T[2] * up[1], T[2] * up[0] - T[0] * up[2], T[0] * up[1] - T[1] * up[0]]
        l = math.sqrt(sum(x * x for x in n)); n = [x / l for x in n]
        b = [T[1] * n[2] - T[2] * n[1], T[2] * n[0] - T[0] * n[2], T[0] * n[1] - T[1] * n[0]]
        rings.append([tuple(p[k] + r * (math.cos(a) * n[k] + math.sin(a) * b[k]) for k in range(3))
                      for a in (2 * math.pi * j / M for j in range(M))])
    tris = []
    for i in range(N):
        A, B = rings[i], rings[(i + 1) % N]
        for j in range(M):
            a, b_, c_, d_ = A[j], A[(j + 1) % M], B[j], B[(j + 1) % M]
            tris += [(a, c_, b_), (b_, c_, d_)]
    with open(path, "wb") as f:
        f.write(b"knot".ljust(80, b" ")); f.write(struct.pack("<I", len(tris)))
        for t in tris:
            f.write(struct.pack("<3f", 0, 0, 0))
            for v in t: f.write(struct.pack("<3f", *v))
            f.write(b"\0\0")
    return rings


m = d("Projects", "lighthouse", "models")
rings = torus_knot_stl(os.path.join(m, "lamp-knot.stl"))
with open(os.path.join(m, "lamp-knot.obj"), "w") as f:
    N, M = len(rings), len(rings[0])
    for rg in rings:
        for v in rg: f.write("v %.5f %.5f %.5f\n" % v)
    for i in range(N):
        for j in range(M):
            a = i * M + j + 1; b = i * M + (j + 1) % M + 1; c = ((i + 1) % N) * M + j + 1; e = ((i + 1) % N) * M + (j + 1) % M + 1
            f.write(f"f {a} {c} {e} {b}\n")

# ---------------------------------------------------------------- code project
P = os.path.join(H, "Projects", "lighthouse")
w(P + "/Cargo.toml", """
    [package]
    name = "lighthouse"
    version = "0.4.2"
    edition = "2024"

    [dependencies]
    serde = { version = "1", features = ["derive"] }
""")
w(P + "/src/main.rs", """
    //! Lighthouse: a tide table for small harbours.

    use std::time::Duration;

    mod beacon;
    mod tide;

    fn main() {
        let harbour = tide::Harbour::named("Reykjavik");
        let table = harbour.table_for(Duration::from_secs(60 * 60 * 24));
        for row in table.rows() {
            println!("{:>5}  {:>6.2} m  {}", row.time, row.height, beacon::signal(row.height));
        }
    }
""")
w(P + "/src/tide.rs", """
    use std::time::Duration;

    pub struct Harbour { pub name: String, pub mean: f64 }
    pub struct Row { pub time: String, pub height: f64 }
    pub struct Table(Vec<Row>);

    impl Harbour {
        pub fn named(name: &str) -> Self { Self { name: name.into(), mean: 2.18 } }

        /// The quarterly report reads this table; keep the columns stable.
        pub fn table_for(&self, span: Duration) -> Table {
            let hours = span.as_secs() / 3600;
            Table((0..hours).map(|h| Row {
                time: format!("{h:02}:00"),
                height: self.mean + 1.9 * ((h as f64) * 0.5059).sin(),
            }).collect())
        }
    }

    impl Table { pub fn rows(&self) -> &[Row] { &self.0 } }
""")
w(P + "/src/beacon.rs", """
    pub fn signal(height: f64) -> &'static str {
        match height {
            h if h > 3.5 => "red   - spring tide",
            h if h > 2.0 => "amber",
            _ => "green",
        }
    }
""")
w(P + "/README.md", """
    # Lighthouse

    A tide table for small harbours.

    ## Usage

    ```sh
    lighthouse --harbour Reykjavik --days 3
    ```

    | Signal | Meaning            |
    |--------|--------------------|
    | green  | safe to moor       |
    | amber  | check the lines    |
    | red    | spring tide        |

    The numbers behind the **quarterly report** come from `src/tide.rs`.
""")
w(P + "/web/index.html", """
    <!doctype html><html><head><meta charset="utf-8"><title>Lighthouse</title>
    <style>body{font:16px system-ui;margin:3rem;background:#14204a;color:#fff6d6}h1{color:#ffd08a}</style></head>
    <body><h1>Lighthouse</h1><p>Tide tables for small harbours.</p></body></html>
""")
w(P + "/web/app.js", "export const signal = h => h > 3.5 ? 'red' : h > 2 ? 'amber' : 'green';\n")
w(P + "/scripts/deploy.sh", "#!/bin/sh\nset -eu\ncargo build --release\nrsync -a target/release/lighthouse harbour:/opt/lighthouse/\n")
w(P + "/data/tides-2026.csv", "date,high,low,harbour\n" + "".join(
    f"2026-{1 + i // 28:02d}-{1 + i % 28:02d},{3.1 + math.sin(i / 4.7):.2f},{0.6 + math.cos(i / 5.1) / 3:.2f},Reykjavik\n" for i in range(300)))
w(P + "/data/harbours.json", '{\n  "harbours": [\n    {"name": "Reykjavik", "mean": 2.18},\n    {"name": "Akureyri", "mean": 0.84},\n    {"name": "Isafjordur", "mean": 1.22}\n  ]\n}\n')

# ---------------------------------------------------------------- documents
S = d(".scratch", "docs")
REPORT = """<html><head><meta charset="utf-8"><style>
body{font-family:'Liberation Serif',serif;font-size:12pt} h1{font-size:26pt;color:#14204a} h2{color:#b0477a}
table{border-collapse:collapse;width:100%%} td,th{border:1px solid #999;padding:5pt 8pt} th{background:#14204a;color:#fff}
</style></head><body>
<h1>%s</h1><p><i>Lighthouse Studio &mdash; prepared for the board, December 2026</i></p>
<h2>Summary</h2><p>Revenue grew 18%% over the year, carried by the harbour subscriptions launched in spring.
The budget for 2027 keeps the team at nine people and moves the tide service to its own servers.</p>
<h2>Figures</h2><table><tr><th>Quarter</th><th>Revenue</th><th>Costs</th><th>Margin</th></tr>
<tr><td>Q1</td><td>184,200</td><td>151,900</td><td>17.5%%</td></tr><tr><td>Q2</td><td>203,750</td><td>158,300</td><td>22.3%%</td></tr>
<tr><td>Q3</td><td>226,100</td><td>163,800</td><td>27.6%%</td></tr><tr><td>Q4</td><td>241,900</td><td>171,200</td><td>29.2%%</td></tr></table>
<h2>Next year</h2><p>Three harbours in the north have asked for the spring tide warning; the pilot starts in February.
The remaining budget goes to the mobile application and to a second lamp model.</p>
<p>%s</p></body></html>"""
LOREM = ("The harbour board reviewed the tide tables each month and compared them with the gauge at the pier. "
         "Where the two disagreed by more than five centimetres the table was corrected and the correction logged. ") * 6


def office(html_name, out_dir, fmt, flt=None):
    run("soffice", "--headless", f"-env:UserInstallation=file://{S}/lo", "--convert-to", fmt + (":" + flt if flt else ""),
        "--outdir", out_dir, html_name, timeout=180)


rep = d("Documents", "Reports")
for title in ["Annual Report 2026", "Quarterly Report Q3", "Board Report - Draft"]:
    src = os.path.join(S, title + ".html")
    open(src, "w").write(REPORT % (title, LOREM))
office(os.path.join(S, "Annual Report 2026.html"), rep, "docx", "MS Word 2007 XML")
office(os.path.join(rep, "Annual Report 2026.docx"), rep, "pdf")
office(os.path.join(S, "Quarterly Report Q3.html"), rep, "odt", "writer8")
office(os.path.join(S, "Board Report - Draft.html"), rep, "rtf", "Rich Text Format")
office(os.path.join(S, "Quarterly Report Q3.html"), S, "docx", "MS Word 2007 XML")
office(os.path.join(S, "Quarterly Report Q3.docx"), rep, "pdf")

csv = os.path.join(S, "Budget 2027.csv")
rows = ["Item,Q1,Q2,Q3,Q4,Total"]
for it, base in [("Salaries", 96000), ("Servers", 8400), ("Travel", 5200), ("Lamp prototypes", 14100), ("Office", 9900),
                 ("Software", 3100), ("Harbour pilots", 12500), ("Mobile app", 21000), ("Insurance", 2800), ("Reserve", 7000)]:
    q = [int(base * (1 + 0.04 * i)) for i in range(4)]
    rows.append(f"{it},{q[0]},{q[1]},{q[2]},{q[3]},{sum(q)}")
open(csv, "w").write("\n".join(rows) + "\n")
office(csv, rep, "xlsx", "Calc MS Excel 2007 XML")
shutil.copy(csv, os.path.join(H, "Documents", "budget-export.csv"))

SLIDES = os.path.join(S, "Report to the Board.html")
open(SLIDES, "w").write("<html><body><h1>Report to the Board</h1><p>Lighthouse Studio, 2026</p>"
                         "<h1>Revenue +18%</h1><p>Harbour subscriptions carried the year.</p>"
                         "<h1>Budget 2027</h1><p>Nine people, our own servers, a mobile application.</p></body></html>")
try:
    office(SLIDES, rep, "pptx", "Impress MS PowerPoint 2007 XML")
except Exception as e:
    print("pptx yok:", e)

inv = d("Documents", "Invoices")
for i in range(1, 37):
    src = os.path.join(S, f"inv{i}.html")
    open(src, "w").write(f"<html><body style='font-family:Liberation Sans'><h1>Invoice 2026-{i:03d}</h1><p>Lighthouse Studio</p>"
                         f"<table border=1 cellpadding=6><tr><th>Item</th><th>Amount</th></tr><tr><td>Harbour subscription</td><td>{1200 + i * 35}.00</td></tr>"
                         f"<tr><td>Tide warning</td><td>{300 + i * 4}.00</td></tr></table></body></html>")
run("soffice", "--headless", f"-env:UserInstallation=file://{S}/lo", "--convert-to", "pdf", "--outdir", S,
    *[os.path.join(S, f"inv{i}.html") for i in range(1, 37)], timeout=400)
for i in range(1, 37):
    shutil.move(os.path.join(S, f"inv{i}.pdf"), os.path.join(inv, f"invoice-2026-{i:03d}.pdf"))

N = d("Documents", "Notes")
w(N + "/meeting-2026-12-08.md", """
    # Board meeting, 8 December

    - **Annual report** goes out on the 18th; Mara checks the figures.
    - Budget 2027: the mobile application is in, the second office is out.
    - The Iceland trip photos go on the site once the report is published.

    > Ask the harbour master about the spring tide warning.
""")
w(N + "/ideas.txt", "lamp that dims with the tide\nharbour map in the report\nbudget: ask for the servers first\n")
w(N + "/trip-iceland.md", "# Iceland, September\n\n1. Reykjavik harbour\n2. Akureyri\n3. The glacier walk\n\nPhotos: `~/Pictures/Iceland 2026`\n")
w(N + "/todo.org", "* TODO Send the annual report\n* TODO Renew the harbour licence\n* DONE Budget draft\n")
w(os.path.join(H, "Documents", "letter-harbour-master.eml"), """
    From: Alex Morgan <alex@lighthouse.example>
    To: Harbour Master <master@harbour.example>
    Subject: Spring tide warning - pilot in February
    Date: Tue, 8 Dec 2026 10:14:00 +0000
    Content-Type: text/plain; charset=utf-8

    Dear Sigrun,

    The annual report is attached. The pilot for the spring tide warning
    starts in February, as the budget for 2027 now allows.

    Alex
""")

# An EPUB written by hand: a public-domain opening.
B = d("Documents", "Books")
with zipfile.ZipFile(os.path.join(B, "The Time Machine - H. G. Wells.epub"), "w") as z:
    z.writestr("mimetype", "application/epub+zip", compress_type=zipfile.ZIP_STORED)
    z.writestr("META-INF/container.xml", '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="c.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
    z.writestr("c.opf", '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="i"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="i">tm</dc:identifier><dc:title>The Harbour at Night</dc:title><dc:creator>A. Morgan</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/></spine></package>')
    z.writestr("c1.xhtml", '<html xmlns="http://www.w3.org/1999/xhtml"><head><title>I</title></head><body><h1>The Harbour at Night</h1><h2>I. The lamp</h2><p>By nine the last boat was in and the harbour belonged to the lamp. It turned once every eight seconds, and whoever kept it learned to count without meaning to: the pier, the breakwater, the open water, the dark.</p><p>Sigrun had kept it for eleven winters. She knew the tide by the sound the chains made, and she wrote it down all the same, because a number written down could be argued with in the morning.</p></body></html>')

# ---------------------------------------------------------------- downloads, copies
D = os.path.join(H, "Downloads")
with zipfile.ZipFile(os.path.join(D, "lighthouse-0.4.2-src.zip"), "w", zipfile.ZIP_DEFLATED) as z:
    for root, _, files in os.walk(P):
        for f in files:
            if f.endswith((".stl", ".obj")): continue
            full = os.path.join(root, f)
            z.write(full, "lighthouse-0.4.2/" + os.path.relpath(full, P))
run("tar", "-czf", os.path.join(D, "iceland-photos.tar.gz"), "-C", os.path.join(H, "Pictures"), "Iceland 2026")
big = os.path.join(D, "iceland-timelapse-4k.mp4")
run("ffmpeg", "-y", "-loop", "1", "-i", os.path.join(svgs, "4.png"), "-vf", "scale=1920:1080,zoompan=z='1+0.0006*on':d=240:s=1920x1080:fps=30,noise=alls=12:allf=t",
    "-t", "8", "-pix_fmt", "yuv420p", "-c:v", "libx264", "-crf", "20", big)
shutil.copy(big, os.path.join(H, "Videos", "iceland-timelapse-4k.mp4"))
shutil.copy(big, os.path.join(H, "Desktop", "timelapse (copy).mp4"))
shutil.copy(os.path.join(rep, "Annual Report 2026.pdf"), os.path.join(D, "Annual Report 2026 (1).pdf"))
shutil.copy(os.path.join(rep, "Annual Report 2026.pdf"), os.path.join(H, "Desktop", "Annual Report 2026.pdf"))
shutil.copy(os.path.join(H, "Pictures", "poster-final.psd"), os.path.join(H, "Desktop", "poster-final.psd"))

shutil.rmtree(svgs)
n = sum(len(f) for _, _, f in os.walk(H))
print("dosya:", n)
