#!/usr/bin/env python3
"""Build `crates/preview/scour-filetype/src/catalog.deflate` from open sources:
1. freedesktop.org `shared-mime-info` XML (extensions, magic bytes, TR/EN names,
   expanded acronyms, and container inheritance).
2. Wikidata (`CC0`, SPARQL `wdt:P1195` extensions, `P1163` MIME, `P178` developer,
   `P4152` BOF magic patterns, and EN/TR labels & descriptions).
3. Curated Android ecosystem, ROM/firmware, and Turkish official formats (`.udf`, `.eyp`).

Binary format (`SFT1`, little-endian, raw DEFLATE compressed):
  magic: b"SFT1"
  u32 string_pool_bytes_len
  [u8; string_pool_bytes_len]   (UTF-8 strings)
  u32 string_count
  [(u32 offset, u16 len); string_count]   (index 0 is always "")
  u32 format_count
  [FormatRecord; format_count]:
    u32 canonical_ext_str
    u32 name_en_str
    u32 name_tr_str
    u32 full_name_str
    u32 desc_en_str
    u32 desc_tr_str
    u32 developer_str
    u32 mime_str
    u8  container_kind   (0=none, 1=zip, 2=xml, 3=text, 4=gzip, 5=sqlite, 6=elf, 7=pe, 8=riff, 9=isobmff, 10=ole2, 11=tar, 12=pdf)
  u32 ext_map_count      (sorted ASCII-lowercase by ext string for binary search!)
  [(u32 ext_str, u16 format_idx); ext_map_count]
  u32 name_map_count     (exact lowercase filename match, e.g. ".nomedia", "payload.bin", "build.prop")
  [(u32 file_name_str, u16 format_idx); name_map_count]
  u32 magic_rule_count   (ordered by descending priority, then specificity)
  [MagicRule; magic_rule_count]:
    u16 format_idx
    u8  priority
    u8  clause_count (1 or 2; all clauses must match)
    for each clause:
      u16 offset
      u16 range_len      (max extra scan offset, usually 0)
      u8  pat_len
      [u8; pat_len] value
      u8  has_mask       (0 or 1)
      if has_mask: [u8; pat_len] mask
"""

from __future__ import annotations

import json
import os
import re
import struct
import sys
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT_PATH = ROOT / "crates" / "preview" / "scour-filetype" / "src" / "catalog.deflate"
MIME_XML = Path("/usr/share/mime/packages/freedesktop.org.xml")

CONTAINER_IDS = {
    "": 0,
    "zip": 1,
    "xml": 2,
    "text": 3,
    "gzip": 4,
    "sqlite": 5,
    "elf": 6,
    "pe": 7,
    "riff": 8,
    "isobmff": 9,
    "ole2": 10,
    "tar": 11,
    "pdf": 12,
}

MIME_TO_CONTAINER = {
    "application/zip": "zip",
    "application/xml": "xml",
    "text/xml": "xml",
    "text/plain": "text",
    "application/gzip": "gzip",
    "application/x-gzip": "gzip",
    "application/vnd.sqlite3": "sqlite",
    "application/x-sqlite3": "sqlite",
    "application/x-executable": "elf",
    "application/x-sharedlib": "elf",
    "application/x-ms-dos-executable": "pe",
    "application/vnd.microsoft.portable-executable": "pe",
    "application/x-riff": "riff",
    "video/mp4": "isobmff",
    "audio/mp4": "isobmff",
    "application/x-ole-storage": "ole2",
    "application/x-tar": "tar",
    "application/pdf": "pdf",
}

GENERIC_DESCS = {
    "file format",
    "filename extension",
    "file extension",
    "computer file format",
    "data format",
    "dosya uzantısı",
    "dosya biçimi",
    "dosya formatı",
    "bilgisayar dosya biçimi",
}

EXT_RE = re.compile(r"^[a-z0-9][a-z0-9._+-]{0,19}$")


def clean_ext(raw: str) -> str | None:
    s = raw.strip().lower()
    if s.startswith("*."):
        s = s[2:]
    elif s.startswith("."):
        s = s[1:]
    if not s or "/" in s or " " in s or "*" in s or "?" in s or "[" in s:
        return None
    if not EXT_RE.match(s):
        return None
    return s


def clean_label(s: str) -> str:
    s = re.sub(r"\s*\((?:file format|format|computing|bilişim|dosya biçimi)\)\s*$", "", s.strip(), flags=re.I)
    s = s[:110].strip()
    if s.lower() in {"unknown", "bilinmeyen", "unknown file", "bilinmeyen dosya"}:
        return ""
    return s


def clean_desc(s: str) -> str:
    s = s.strip()
    if not s or s.lower() in GENERIC_DESCS:
        return ""
    if len(s) > 160:
        cut = s[:157].rsplit(" ", 1)[0]
        s = cut + "…"
    return s


def decode_mime_escape(val: str) -> bytes:
    out = bytearray()
    i = 0
    n = len(val)
    while i < n:
        ch = val[i]
        if ch == "\\" and i + 1 < n:
            nxt = val[i + 1]
            if nxt == "n":
                out.append(0x0A)
                i += 2
                continue
            if nxt == "r":
                out.append(0x0D)
                i += 2
                continue
            if nxt == "t":
                out.append(0x09)
                i += 2
                continue
            if nxt == "\\":
                out.append(0x5C)
                i += 2
                continue
            if nxt == "x" and i + 3 < n:
                try:
                    out.append(int(val[i + 2 : i + 4], 16))
                    i += 4
                    continue
                except ValueError:
                    pass
            if nxt in "01234567":
                oct_digits = val[i + 1 : i + 4]
                m = re.match(r"^[0-7]{1,3}", oct_digits)
                if m:
                    out.append(int(m.group(0), 8) & 0xFF)
                    i += 1 + len(m.group(0))
                    continue
        b = ch.encode("latin1", errors="ignore")
        if b:
            out.extend(b)
        i += 1
    return bytes(out)


def parse_match_elem(elem: ET.Element) -> tuple[int, int, bytes, bytes | None] | None:
    mtype = elem.attrib.get("type", "string")
    off_str = elem.attrib.get("offset", "0")
    val_str = elem.attrib.get("value", "")
    mask_str = elem.attrib.get("mask")
    if ":" in off_str:
        a, b = off_str.split(":", 1)
        try:
            offset = int(a)
            end = int(b)
            range_len = max(0, min(128, end - offset))
        except ValueError:
            return None
    else:
        try:
            offset = int(off_str)
            range_len = 0
        except ValueError:
            return None
    if offset < 0 or offset > 240:
        return None

    mask_bytes: bytes | None = None
    if mtype == "string":
        pat = decode_mime_escape(val_str)
        if mask_str:
            if mask_str.startswith("0x"):
                hx = mask_str[2:]
                if len(hx) % 2 == 1:
                    hx = "0" + hx
                try:
                    mb = bytes.fromhex(hx)
                    if len(mb) == len(pat):
                        mask_bytes = mb
                except ValueError:
                    pass
    else:
        try:
            num = int(val_str, 0)
        except ValueError:
            return None
        fmt = {
            "byte": "<B",
            "big16": ">H",
            "little16": "<H",
            "host16": "<H",
            "big32": ">I",
            "little32": "<I",
            "host32": "<I",
        }.get(mtype)
        if not fmt:
            return None
        try:
            pat = struct.pack(fmt, num)
        except struct.error:
            return None
        if mask_str:
            try:
                mnum = int(mask_str, 0)
                mask_bytes = struct.pack(fmt, mnum)
            except (ValueError, struct.error):
                pass

    if not pat or len(pat) > 48 or offset + range_len + len(pat) > 256:
        return None
    return (offset, range_len, pat, mask_bytes)


def load_freedesktop() -> tuple[dict[str, dict], dict[str, str], dict[str, str], list[tuple[str, int, list]]]:
    """Return (formats_by_key, ext_to_key, name_to_key, magic_rules)."""
    formats: dict[str, dict] = {}
    ext_to_key: dict[str, str] = {}
    name_to_key: dict[str, str] = {}
    magic_rules: list[tuple[str, int, list]] = []

    if not MIME_XML.exists():
        return formats, ext_to_key, name_to_key, magic_rules

    ns = {"m": "http://www.freedesktop.org/standards/shared-mime-info"}
    XML_LANG = "{http://www.w3.org/XML/1998/namespace}lang"
    tree = ET.parse(MIME_XML)
    root = tree.getroot()

    raw_parents: dict[str, list[str]] = {}
    for mt in root.findall("m:mime-type", ns):
        mime = mt.attrib["type"]
        en_name = ""
        tr_name = ""
        for c in mt.findall("m:comment", ns):
            lang = c.attrib.get(XML_LANG, "")
            if not lang and c.text:
                en_name = c.text.strip()
            elif lang == "tr" and c.text:
                tr_name = c.text.strip()
        acro = mt.findtext("m:acronym", default="", namespaces=ns).strip()
        exp = mt.findtext("m:expanded-acronym", default="", namespaces=ns).strip()
        full_name = f"{exp} ({acro})" if exp and acro else exp

        parents = [s.attrib["type"] for s in mt.findall("m:sub-class-of", ns) if "type" in s.attrib]
        raw_parents[mime] = parents

        exts: list[str] = []
        exact_names: list[str] = []
        for g in mt.findall("m:glob", ns):
            pat = g.attrib.get("pattern", "").strip()
            if pat.startswith("*."):
                ce = clean_ext(pat)
                if ce and ce not in exts:
                    exts.append(ce)
            elif pat and not any(ch in pat for ch in "*?[/"):
                nm = pat.lower()
                if nm not in exact_names:
                    exact_names.append(nm)

        if en_name.lower() in {"unknown", "unknown file"}:
            en_name = ""
        if tr_name.lower() in {"bilinmeyen", "bilinmeyen dosya"}:
            tr_name = ""
        if not en_name and not exts and not exact_names:
            continue

        formats[mime] = {
            "ext": exts[0] if exts else "",
            "exts": exts,
            "name_en": en_name or (exts[0].upper() + " File" if exts else mime),
            "name_tr": tr_name,
            "full_name": full_name,
            "desc_en": "",
            "desc_tr": "",
            "developer": "",
            "mime": mime,
            "container": "",
        }
        for e in exts:
            ext_to_key.setdefault(e, mime)
        for nm in exact_names:
            name_to_key.setdefault(nm, mime)

        for mag in mt.findall("m:magic", ns):
            prio = max(1, min(100, int(mag.attrib.get("priority", "50"))))
            for m0 in mag.findall("m:match", ns):
                c0 = parse_match_elem(m0)
                if not c0:
                    continue
                children = m0.findall("m:match", ns)
                if children:
                    added_child = False
                    for m1 in children:
                        c1 = parse_match_elem(m1)
                        if c1:
                            magic_rules.append((mime, prio, [c0, c1]))
                            added_child = True
                    if not added_child:
                        magic_rules.append((mime, prio, [c0]))
                else:
                    magic_rules.append((mime, prio, [c0]))

    def resolve_container(mime: str, seen: set[str] | None = None) -> str:
        if seen is None:
            seen = set()
        if mime in seen:
            return ""
        seen.add(mime)
        for p in raw_parents.get(mime, []):
            if p in MIME_TO_CONTAINER:
                return MIME_TO_CONTAINER[p]
            sub = resolve_container(p, seen)
            if sub:
                return sub
        if mime.endswith("+zip"):
            return "zip"
        if mime.endswith("+xml"):
            return "xml"
        if mime.startswith("text/"):
            return "text"
        return ""

    for mime, rec in formats.items():
        rec["container"] = resolve_container(mime)

    return formats, ext_to_key, name_to_key, magic_rules


def parse_pronom_bof(pattern: str) -> tuple[int, int, bytes, bytes | None] | None:
    """Parse simple Wikidata P4152 hex BOF signatures like '38425053' or '{4}66747970'."""
    s = pattern.strip()
    offset = 0
    range_len = 0
    if s.startswith("{"):
        end = s.find("}")
        if end <= 1:
            return None
        inside = s[1:end]
        s = s[end + 1 :]
        if "-" in inside:
            a, b = inside.split("-", 1)
            if not (a.isdigit() and b.isdigit()):
                return None
            offset = int(a)
            range_len = min(64, max(0, int(b) - offset))
        elif inside.isdigit():
            offset = int(inside)
        else:
            return None
    m = re.match(r"^([0-9A-Fa-f]{8,64})", s)
    if not m:
        return None
    hx = m.group(1)
    if len(hx) % 2 == 1:
        hx = hx[:-1]
    if len(hx) < 8:
        return None
    pat = bytes.fromhex(hx)
    if offset + range_len + len(pat) > 256:
        return None
    return (offset, range_len, pat, None)


def sparql_get(query: str) -> list[dict]:
    url = "https://query.wikidata.org/sparql?" + urllib.parse.urlencode({"query": query, "format": "json"})
    req = urllib.request.Request(
        url,
        headers={"User-Agent": "ScourFormatCatalogBuilder/1.0 (https://github.com/revisetouch/scour)"},
    )
    with urllib.request.urlopen(req, timeout=45) as resp:
        payload = json.loads(resp.read().decode("utf-8"))
    return payload.get("results", {}).get("bindings", [])


def fetch_wikidata() -> list[dict]:
    cache_file = Path(os.environ.get("SCOUR_WD_CACHE", "/tmp/scour-wd-filetypes.json"))
    if cache_file.exists() and "--refresh" not in sys.argv:
        try:
            return json.loads(cache_file.read_text("utf-8"))
        except Exception:
            pass
    # Fast flat queries without GROUP BY avoid Wikidata Blazegraph Cartesian timeouts.
    q_en = """
SELECT ?item ?ext ?itemLabel ?itemDescription WHERE {
  ?item wdt:P1195 ?ext .
  SERVICE wikibase:label { bd:serviceParam wikibase:language "en". }
}
"""
    q_tr = """
SELECT ?item ?trLabel ?trDesc WHERE {
  { SELECT DISTINCT ?item WHERE { ?item wdt:P1195 [] . } }
  OPTIONAL { ?item rdfs:label ?trLabel FILTER(LANG(?trLabel) = "tr") }
  OPTIONAL { ?item schema:description ?trDesc FILTER(LANG(?trDesc) = "tr") }
  FILTER(BOUND(?trLabel) || BOUND(?trDesc))
}
"""
    q_props = """
SELECT ?item ?mime ?magic ?devLabel WHERE {
  { SELECT DISTINCT ?item WHERE { ?item wdt:P1195 [] . } }
  OPTIONAL { ?item wdt:P1163 ?mime . }
  OPTIONAL {
    ?item p:P4152 ?mstmt .
    ?mstmt ps:P4152 ?magic ;
           pq:P2210 wd:Q52820465 .
  }
  OPTIONAL { ?item wdt:P178 ?dev . ?dev rdfs:label ?devLabel FILTER(LANG(?devLabel) = "en") }
  FILTER(BOUND(?mime) || BOUND(?magic) || BOUND(?devLabel))
}
"""
    try:
        items: dict[str, dict] = {}
        for r in sparql_get(q_en):
            uri = r["item"]["value"]
            it = items.setdefault(
                uri,
                {
                    "item": {"value": uri},
                    "ext_set": [],
                    "enLabel": "",
                    "enDesc": "",
                    "trLabel": "",
                    "trDesc": "",
                    "mime": "",
                    "magic": "",
                    "dev": "",
                },
            )
            ext = r.get("ext", {}).get("value", "")
            if ext and ext not in it["ext_set"]:
                it["ext_set"].append(ext)
            lbl = r.get("itemLabel", {}).get("value", "")
            if lbl and not lbl.startswith("Q"):
                it["enLabel"] = lbl
            dsc = r.get("itemDescription", {}).get("value", "")
            if dsc:
                it["enDesc"] = dsc

        for r in sparql_get(q_tr):
            it = items.get(r["item"]["value"])
            if not it:
                continue
            if "trLabel" in r and not it["trLabel"]:
                it["trLabel"] = r["trLabel"]["value"]
            if "trDesc" in r and not it["trDesc"]:
                it["trDesc"] = r["trDesc"]["value"]

        for r in sparql_get(q_props):
            it = items.get(r["item"]["value"])
            if not it:
                continue
            if "mime" in r and not it["mime"]:
                it["mime"] = r["mime"]["value"]
            if "magic" in r and not it["magic"]:
                it["magic"] = r["magic"]["value"]
            if "devLabel" in r and not it["dev"]:
                it["dev"] = r["devLabel"]["value"]

        out = []
        for it in items.values():
            out.append(
                {
                    "item": it["item"],
                    "exts": {"value": "|".join(it["ext_set"])},
                    "enLabel": {"value": it["enLabel"]},
                    "trLabel": {"value": it["trLabel"]},
                    "enDesc": {"value": it["enDesc"]},
                    "trDesc": {"value": it["trDesc"]},
                    "mimeSample": {"value": it["mime"]},
                    "magicSample": {"value": it["magic"]},
                    "dev": {"value": it["dev"]},
                }
            )
        try:
            cache_file.write_text(json.dumps(out), "utf-8")
        except Exception:
            pass
        return out
    except Exception as exc:
        print(f"warning: Wikidata fetch failed ({exc}); continuing with local + curated sources", file=sys.stderr)
        return []


CURATED_FORMATS: list[dict] = [
    # --- Android Ecosystem & Runtime ---
    {
        "key": "curated/apk",
        "exts": ["apk"],
        "name_en": "Android Application Package",
        "name_tr": "Android Uygulama Paketi",
        "full_name": "Android Application Package (APK)",
        "desc_en": "Compiled Android app archive containing DEX bytecode, resources, manifest, and signing certificates.",
        "desc_tr": "DEX bayt kodu, kaynaklar, AndroidManifest ve imza sertifikalarını barındıran kurulabilir Android paketi.",
        "developer": "Google / Open Handset Alliance",
        "mime": "application/vnd.android.package-archive",
        "container": "zip",
    },
    {
        "key": "curated/aab",
        "exts": ["aab"],
        "name_en": "Android App Bundle",
        "name_tr": "Android Uygulama Demeti (App Bundle)",
        "full_name": "Android App Bundle (AAB)",
        "desc_en": "Google Play publishing bundle from which device-specific split APKs are generated.",
        "desc_tr": "Google Play'in cihaza özel bölünmüş APK paketleri üretmek için kullandığı yayınlama biçimi.",
        "developer": "Google",
        "mime": "application/x-authorware-bin",
        "container": "zip",
    },
    {
        "key": "curated/xapk",
        "exts": ["xapk"],
        "name_en": "XAPK Split App & OBB Package",
        "name_tr": "XAPK Bölünmüş Uygulama ve OBB Paketi",
        "full_name": "Extended Android Package (XAPK)",
        "desc_en": "Combined archive packaging split APKs and OBB expansion assets together with manifest.json.",
        "desc_tr": "Bölünmüş APK dosyalarını ve büyük OBB oyun/veri varlıklarını tek ZIP içinde toplayan kurulum paketi.",
        "developer": "APKPure",
        "mime": "application/vnd.android.xapk",
        "container": "zip",
    },
    {
        "key": "curated/apks",
        "exts": ["apks"],
        "name_en": "Split APKs Archive",
        "name_tr": "Bölünmüş APK Arşivi (Split APKs)",
        "full_name": "Split APKs Archive (APKS)",
        "desc_en": "ZIP bundle holding base and configuration split APKs generated by bundletool or SAI.",
        "desc_tr": "Taban APK ile ekran/dil/işlemci bölünmüş APK parçalarını bir arada tutan arşiv.",
        "developer": "Google bundletool / SAI",
        "mime": "application/vnd.android.apks",
        "container": "zip",
    },
    {
        "key": "curated/apkm",
        "exts": ["apkm"],
        "name_en": "APKMirror Split Bundle",
        "name_tr": "APKMirror Bölünmüş Uygulama Paketi",
        "full_name": "APKMirror App Bundle (APKM)",
        "desc_en": "Split APK distribution archive containing base and ABI/DPI split packages.",
        "desc_tr": "Taban ve mimari/ekran yoğunluğu APK bileşenlerini içeren bölünmüş kurulum paketi.",
        "developer": "APKMirror",
        "mime": "application/vnd.apkm",
        "container": "zip",
    },
    {
        "key": "curated/apex",
        "exts": ["apex"],
        "name_en": "Android APEX System Module",
        "name_tr": "Android APEX Sistem Modülü",
        "full_name": "Android Pony EXpress (APEX)",
        "desc_en": "Signed modular Android OS component updated independently via Project Mainline.",
        "desc_tr": "Project Mainline kapsamında bağımsız güncellenebilen imzalı düşük seviye Android sistem modülü.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.apex",
        "container": "zip",
    },
    {
        "key": "curated/aar",
        "exts": ["aar"],
        "name_en": "Android Archive Library",
        "name_tr": "Android Kütüphane Arşivi",
        "full_name": "Android Archive (AAR)",
        "desc_en": "Compiled Android library bundle containing classes.jar, UI resources, JNI libs, and AndroidManifest.xml.",
        "desc_tr": "Derlenmiş kod (classes.jar), arayüz kaynakları ve yerel JNI kütüphanelerini içeren Android geliştirici paketi.",
        "developer": "Google / Android SDK",
        "mime": "application/vnd.android.aar",
        "container": "zip",
    },
    {
        "key": "curated/obb",
        "exts": ["obb"],
        "name_en": "Android Opaque Binary Blob",
        "name_tr": "Android Ek Veri Dosyası (OBB)",
        "full_name": "Opaque Binary Blob (OBB)",
        "desc_en": "Expansion data asset (game textures, audio, maps) stored under Android/obb for large apps.",
        "desc_tr": "Büyük Android oyun ve uygulamalarının grafik, ses ve harita gibi ek verilerini taşıyan paket.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.obb",
        "container": "",
    },
    {
        "key": "curated/dex",
        "exts": ["dex"],
        "name_en": "Dalvik Executable Bytecode",
        "name_tr": "Dalvik Çalıştırılabilir Bayt Kodu",
        "full_name": "Dalvik Executable (DEX)",
        "desc_en": "Register-based bytecode executed by Android Runtime (ART) and Dalvik VM inside APK packages.",
        "desc_tr": "Android Sanal Makinesi (ART / Dalvik) tarafından çalıştırılan derlenmiş uygulama bayt kodu.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.dex",
        "container": "",
        "magic": [(85, [(0, 0, b"dex\n", None)])],
    },
    {
        "key": "curated/odex",
        "exts": ["odex"],
        "name_en": "Optimized Dalvik Executable",
        "name_tr": "Eniyilenmiş Dalvik/ART Kodu (ODEX)",
        "full_name": "Optimized Dalvik Executable (ODEX)",
        "desc_en": "Device-preoptimized bytecode or AOT-compiled ELF code generated on Android for faster app startup.",
        "desc_tr": "Uygulamanın cihazda hızlı açılması için önceden eniyilenmiş veya makine koduna derlenmiş Android bayt kodu.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.odex",
        "container": "elf",
        "magic": [(85, [(0, 0, b"dey\n", None)])],
    },
    {
        "key": "curated/vdex",
        "exts": ["vdex"],
        "name_en": "Android Verified DEX File",
        "name_tr": "Doğrulanmış Android DEX Dosyası (VDEX)",
        "full_name": "Verified DEX (VDEX)",
        "desc_en": "Uncompressed DEX bytecode alongside ART verification metadata to skip re-verification at boot.",
        "desc_tr": "ART doğrulama verileriyle birlikte saklanan ve açılışta yeniden doğrulamayı atlatan DEX dosyası.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.vdex",
        "container": "",
        "magic": [(85, [(0, 0, b"vdex", None)])],
    },
    {
        "key": "curated/oat",
        "exts": ["oat"],
        "name_en": "Android ART Ahead-of-Time Binary",
        "name_tr": "Android ART Önceden Derlenmiş İkili (OAT)",
        "full_name": "ART Ahead-of-Time Binary (OAT)",
        "desc_en": "ELF shared object produced by dex2oat containing native machine code for Android Runtime.",
        "desc_tr": "dex2oat tarafından üretilen ve yerel işlemci makine kodu içeren Android ART çalıştırılabilir dosyası.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.oat",
        "container": "elf",
    },
    {
        "key": "curated/art",
        "exts": ["art"],
        "name_en": "Android ART Heap Image",
        "name_tr": "Android ART Bellek Önyükleme Kalıbı",
        "full_name": "Android Runtime Boot/App Image (ART)",
        "desc_en": "Pre-initialized object heap snapshot mapped directly into memory by Android Runtime.",
        "desc_tr": "Sık kullanılan sınıf ve nesneleri belleğe doğrudan eşleyerek uygulama açılışını hızlandıran ART kalıbı.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.art",
        "container": "",
        "magic": [(85, [(0, 0, b"art\n", None)])],
    },
    {
        "key": "curated/arsc",
        "exts": ["arsc"],
        "name_en": "Android Compiled Resource Table",
        "name_tr": "Derlenmiş Android Kaynak Tablosu",
        "full_name": "Android Resource Table (resources.arsc)",
        "desc_en": "Binary index mapping Android resource IDs to localized strings, styles, dimensions, and drawables.",
        "desc_tr": "Uygulama içi kaynak kimliklerini çeviri dizgeleri, temalar ve görsellerle eşleyen ikili tablo.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.arsc",
        "container": "",
        "names": ["resources.arsc"],
        "magic": [(75, [(0, 0, b"\x02\x00\x0c\x00", None)])],
    },
    {
        "key": "curated/axml",
        "exts": ["axml"],
        "name_en": "Android Binary XML",
        "name_tr": "İkili Android XML Dosyası",
        "full_name": "Android Binary XML (AXML)",
        "desc_en": "Compiled compact binary XML format used for AndroidManifest.xml and layouts inside APKs.",
        "desc_tr": "APK paketlerinin içindeki AndroidManifest.xml ve arayüz şablonlarında kullanılan sıkı ikili XML biçimi.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.axml",
        "container": "",
        "magic": [(78, [(0, 0, b"\x03\x00\x08\x00", None)])],
    },
    {
        "key": "curated/smali",
        "exts": ["smali"],
        "name_en": "Smali Dalvik Disassembly",
        "name_tr": "Smali Dalvik/DEX Çevirici Kodu",
        "full_name": "Smali / Baksmali Assembly",
        "desc_en": "Human-readable assembly representation of Android Dalvik/DEX bytecode.",
        "desc_tr": "Android DEX bayt kodunun insan tarafından okunabilir ve düzenlenebilir çevirici (assembly) metni.",
        "developer": "JesusFreke",
        "mime": "text/x-smali",
        "container": "text",
    },
    {
        "key": "curated/android-boot",
        "exts": [],
        "name_en": "Android Boot / Recovery Image",
        "name_tr": "Android Önyükleme / Kurtarma Kalıbı (boot.img)",
        "full_name": "Android Boot Image",
        "desc_en": "Flashable Android partition image packaging the Linux kernel, ramdisk, and kernel command line.",
        "desc_tr": "Linux çekirdeği (kernel), ramdisk ve önyükleme parametrelerini barındıran Android bölüm kalıbı.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.boot-image",
        "container": "",
        "names": ["boot.img", "recovery.img", "vendor_boot.img", "init_boot.img"],
        "magic": [(92, [(0, 0, b"ANDROID!", None)])],
    },
    {
        "key": "curated/android-sparse",
        "exts": [],
        "name_en": "Android Sparse Filesystem Image",
        "name_tr": "Android Seyrek Dosya Sistemi Kalıbı (Sparse Image)",
        "full_name": "Android Sparse Image (simg)",
        "desc_en": "Compressed partition image skipping zero blocks, flashed via fastboot to system/vendor/userdata.",
        "desc_tr": "Boş blokları atlayarak sıkıştırılmış, fastboot ile yazılan Android sistem/veri bölüm kalıbı.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.sparse-image",
        "container": "",
        "magic": [(90, [(0, 0, b"\x3a\xff\x26\xed", None)])],
    },
    {
        "key": "curated/android-ota-payload",
        "exts": [],
        "name_en": "Android A/B OTA Update Payload",
        "name_tr": "Android OTA Sistem Güncelleme Paketi (payload.bin)",
        "full_name": "ChromiumOS / Android Delta Update Payload (CrAU)",
        "desc_en": "Signed partition update stream inside Android ROM zips containing compressed partition images.",
        "desc_tr": "Android ROM ve OTA güncellemelerinin içindeki sistem bölümlerini barındıran imzalı güncelleme akışı.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.ota-payload",
        "container": "",
        "names": ["payload.bin"],
        "magic": [(92, [(0, 0, b"CrAU", None)])],
    },
    {
        "key": "curated/adb-backup",
        "exts": ["ab"],
        "name_en": "Android ADB Backup Archive",
        "name_tr": "Android ADB Yedek Arşivi",
        "full_name": "Android Debug Bridge Backup (AB)",
        "desc_en": "Compressed and optionally AES-encrypted tar stream created by `adb backup`.",
        "desc_tr": "`adb backup` komutuyla oluşturulan sıkıştırılmış (ve isteğe bağlı şifrelenmiş) uygulama veri yedeği.",
        "developer": "Google / AOSP",
        "mime": "application/vnd.android.backup",
        "container": "",
        "magic": [(92, [(0, 0, b"ANDROID BACKUP\n", None)])],
    },
    {
        "key": "curated/ozip",
        "exts": ["ozip"],
        "name_en": "OPPO / Realme Encrypted Firmware",
        "name_tr": "OPPO / Realme Şifreli Yazılım Paketi (OZIP)",
        "full_name": "OPPO Encrypted Firmware Package (OZIP)",
        "desc_en": "AES-encrypted ColorOS/RealmeUI system update archive.",
        "desc_tr": "ColorOS ve RealmeUI cihaz güncellemelerinde kullanılan AES şifreli sistem yazılım paketi.",
        "developer": "OPPO / Realme",
        "mime": "application/vnd.oppo.ozip",
        "container": "",
        "magic": [(92, [(0, 0, b"OPPOENCRYPT!", None)])],
    },
    {
        "key": "curated/jks",
        "exts": ["jks", "keystore"],
        "name_en": "Java / Android Signing KeyStore",
        "name_tr": "Java / Android İmza Anahtar Deposu (KeyStore)",
        "full_name": "Java KeyStore (JKS)",
        "desc_en": "Password-protected repository of cryptographic keys and certificates used to sign Android apps.",
        "desc_tr": "Android uygulamalarını imzalamak için kullanılan özel anahtar ve sertifikaları tutan şifreli depo.",
        "developer": "Sun Microsystems / Oracle",
        "mime": "application/x-java-keystore",
        "container": "",
        "magic": [(85, [(0, 0, b"\xfe\xed\xfe\xed", None)])],
    },
    {
        "key": "curated/nomedia",
        "exts": ["nomedia"],
        "name_en": "Android Media Scanner Exclusion Marker",
        "name_tr": "Android Medya Tarayıcı Gizleme İşaretçisi (.nomedia)",
        "full_name": "Android .nomedia Marker",
        "desc_en": "Empty marker file instructing Android's media indexer to hide photos, videos, and audio in this folder.",
        "desc_tr": "Bulunduğu klasördeki fotoğraf, video ve seslerin Galeri/Müzik uygulamalarında listelenmesini engelleyen işaret dosyası.",
        "developer": "Google / AOSP",
        "mime": "application/x-android-nomedia",
        "container": "",
        "names": [".nomedia"],
    },
    {
        "key": "curated/prop",
        "exts": ["prop"],
        "name_en": "Android System Properties File",
        "name_tr": "Android Sistem Özellikleri Yapılandırması",
        "full_name": "Android System Properties (build.prop)",
        "desc_en": "Key-value configuration defining Android device model, SDK level, HAL flags, and Magisk module metadata.",
        "desc_tr": "Android cihaz modeli, sürüm bilgisi, donanım bayrakları veya Magisk modül tanımlarını tutan anahtar-değer dosyası.",
        "developer": "Google / AOSP",
        "mime": "text/x-android-properties",
        "container": "text",
        "names": ["build.prop", "default.prop", "module.prop", "system.prop"],
    },
    {
        "key": "curated/crypt15",
        "exts": ["crypt15", "crypt14", "crypt12"],
        "name_en": "WhatsApp Encrypted Chat Backup",
        "name_tr": "WhatsApp Şifreli Sohbet Yedeği",
        "full_name": "WhatsApp AES-GCM Encrypted SQLite Backup",
        "desc_en": "End-to-end encrypted WhatsApp message database backup stored on Android storage.",
        "desc_tr": "Android depolamasında saklanan uçtan uca AES-GCM şifreli WhatsApp mesajlaşma veritabanı yedeği.",
        "developer": "WhatsApp / Meta",
        "mime": "application/x-whatsapp-crypt",
        "container": "",
    },
    {
        "key": "curated/thumbdata",
        "exts": ["thumbdata3", "thumbdata4"],
        "name_en": "Android Gallery Thumbnail Cache",
        "name_tr": "Android Galeri Küçük Resim Önbelleği",
        "full_name": "Android MediaStore Thumbnail Cache",
        "desc_en": "Indexed cache file storing preview thumbnails for photos and videos under DCIM/.thumbnails.",
        "desc_tr": "DCIM/.thumbnails altında fotoğraf ve videoların küçük önizlemelerini saklayan önbellek dosyası.",
        "developer": "Google / AOSP",
        "mime": "application/x-android-thumbdata",
        "container": "",
    },
    {
        "key": "curated/hprof",
        "exts": ["hprof"],
        "name_en": "JVM / Android Memory Heap Dump",
        "name_tr": "JVM / Android Bellek Yığını Dökümü (HPROF)",
        "full_name": "Java / Android Heap Profile (HPROF)",
        "desc_en": "Snapshot of live Java/Kotlin objects and memory allocations for leak and crash diagnostics.",
        "desc_tr": "Bellek sızıntısı analizi için çalışan Java/Kotlin nesnelerinin anlık bellek dökümü.",
        "developer": "Sun / Oracle / Google",
        "mime": "application/vnd.java.hprof",
        "container": "",
        "magic": [(88, [(0, 0, b"JAVA PROFILE 1.0", None)])],
    },
    {
        "key": "curated/perfetto",
        "exts": ["perfetto-trace", "pftrace"],
        "name_en": "Perfetto System & CPU Trace",
        "name_tr": "Perfetto Sistem ve İşlemci İzleme Kaydı",
        "full_name": "Perfetto Protobuf System Trace",
        "desc_en": "Protobuf-encoded performance trace capturing Android kernel scheduling,Binder calls, and frame timings.",
        "desc_tr": "Android çekirdek zamanlaması, kare süreleri ve uygulama performansını kaydeden Perfetto izleme dosyası.",
        "developer": "Google / Perfetto",
        "mime": "application/x-perfetto-trace",
        "container": "",
    },
    # --- Turkish Official & Legal Ecosystem ---
    {
        "key": "curated/udf",
        "exts": ["udf"],
        "name_en": "UYAP Document Format",
        "name_tr": "UYAP Doküman Formatı (Ulusal Yargı Ağı Belgesi)",
        "full_name": "Ulusal Yargı Ağı Bilişim Sistemi Dokümanı (UDF)",
        "desc_en": "Signed or unsigned legal document container (ZIP with content.xml) used by the Turkish Ministry of Justice.",
        "desc_tr": "T.C. Adalet Bakanlığı UYAP sisteminde kullanılan, biçimli metin (content.xml) ve elektronik imza barındıran resmi yargı belgesi.",
        "developer": "T.C. Adalet Bakanlığı",
        "mime": "application/vnd.uyap.udf+zip",
        "container": "zip",
    },
    {
        "key": "curated/eyp",
        "exts": ["eyp"],
        "name_en": "Turkish Official E-Correspondence Package",
        "name_tr": "Resmi E-Yazışma Paketi (EYP)",
        "full_name": "Elektronik Yazışma Paketi (EYP)",
        "desc_en": "OPC/ZIP container holding official Turkish government correspondence metadata, PDF body, and e-signatures.",
        "desc_tr": "Kamu kurumları arası resmi yazışmalarda üstveri, üst yazı, ekler ve e-imzayı bir arada taşıyan standart paket.",
        "developer": "T.C. Cumhurbaşkanlığı Dijital Dönüşüm Ofisi",
        "mime": "application/vnd.tr.eyp+zip",
        "container": "zip",
    },
    # --- Popular CAD, 3D, Game, GIS & Dev Formats ---
    {
        "key": "curated/dwg",
        "exts": ["dwg"],
        "name_en": "AutoCAD Drawing Database",
        "name_tr": "AutoCAD 2B/3B Teknik Çizim Veritabanı",
        "full_name": "AutoCAD Drawing (DWG)",
        "desc_en": "Binary vector CAD database storing 2D/3D geometry, layers, blocks, and engineering metadata.",
        "desc_tr": "2B ve 3B mühendislik/mimarlık vektör geometrisi, katmanlar ve blokları saklayan ikili CAD tasarım dosyası.",
        "developer": "Autodesk",
        "mime": "image/vnd.dwg",
        "container": "",
        "magic": [(88, [(0, 0, b"AC10", None)])],
    },
    {
        "key": "curated/dxf",
        "exts": ["dxf"],
        "name_en": "Drawing Exchange Format",
        "name_tr": "CAD Çizim Değişim Biçimi (DXF)",
        "full_name": "AutoCAD Drawing Exchange Format (DXF)",
        "desc_en": "Interoperable CAD vector data format designed for exchanging drawings across CAD programs.",
        "desc_tr": "Farklı CAD yazılımları arasında teknik çizim alışverişi için tasarlanmış açık vektör veri biçimi.",
        "developer": "Autodesk",
        "mime": "image/vnd.dxf",
        "container": "",
    },
    {
        "key": "curated/step",
        "exts": ["step", "stp"],
        "name_en": "STEP 3D CAD Product Model",
        "name_tr": "STEP 3B Endüstriyel CAD Ürün Modeli",
        "full_name": "ISO 10303-21 STEP CAD Model",
        "desc_en": "ISO standard 3D mechanical CAD exchange format representing exact NURBS solids and assemblies.",
        "desc_tr": "Mekanik tasarım ve üretim yazılımları arasında hassas 3B katı model ve montaj aktaran ISO 10303 standardı.",
        "developer": "ISO (ISO 10303)",
        "mime": "model/step",
        "container": "text",
        "magic": [(88, [(0, 0, b"ISO-10303-21;", None)])],
    },
    {
        "key": "curated/fbx",
        "exts": ["fbx"],
        "name_en": "Autodesk Filmbox 3D Scene",
        "name_tr": "Filmbox 3B Model ve Animasyon Sahnesi (FBX)",
        "full_name": "Autodesk Filmbox (FBX)",
        "desc_en": "3D asset exchange format carrying meshes, skeletal rigging, skinning, materials, and keyframe animation.",
        "desc_tr": "Oyun motorları ve 3B yazılımlar arasında model, iskelet sistemi, kaplama ve animasyon taşıyan sahne dosyası.",
        "developer": "Kaydara / Autodesk",
        "mime": "application/octet-stream",
        "container": "",
        "magic": [(90, [(0, 0, b"Kaydara FBX Binary", None)])],
    },
    {
        "key": "curated/glb",
        "exts": ["glb"],
        "name_en": "Binary glTF 3D Asset",
        "name_tr": "İkili glTF 3B Sahne ve Model Dosyası (GLB)",
        "full_name": "GL Transmission Format Binary (GLB)",
        "desc_en": "Royalty-free Khronos binary container bundling 3D meshes, PBR textures, and scene hierarchy.",
        "desc_tr": "3B ağ yapısını, PBR dokularını ve sahne hiyerarşisini tek ikili dosyada sunan Khronos standardı.",
        "developer": "Khronos Group",
        "mime": "model/gltf-binary",
        "container": "",
        "magic": [(90, [(0, 0, b"glTF", None)])],
    },
    {
        "key": "curated/vpk",
        "exts": ["vpk"],
        "name_en": "Valve Pak Game Asset Archive",
        "name_tr": "Valve Pak Oyun Veri Arşivi (VPK)",
        "full_name": "Valve Pak (VPK)",
        "desc_en": "Uncompressed archive format used by Source and Source 2 engine games for maps, models, and sounds.",
        "desc_tr": "Source ve Source 2 oyun motorlarının harita, model, doku ve ses varlıklarını paketlediği arşiv.",
        "developer": "Valve",
        "mime": "application/x-vpk",
        "container": "",
        "magic": [(88, [(0, 0, b"\x34\x12\xaa\x55", None)])],
    },
    {
        "key": "curated/gguf",
        "exts": ["gguf"],
        "name_en": "GGUF Quantized AI Model Weights",
        "name_tr": "GGUF Kuantize Yapay Zeka Model Ağırlıkları",
        "full_name": "GGML Universal File (GGUF)",
        "desc_en": "Self-contained binary tensor and tokenizer file used by llama.cpp and local LLM runtimes.",
        "desc_tr": "llama.cpp ve yerel büyük dil modeli motorlarının kullandığı, sözlük ve kuantize tensörleri barındıran model dosyası.",
        "developer": "Georgi Gerganov / ggml",
        "mime": "application/x-gguf",
        "container": "",
        "magic": [(92, [(0, 0, b"GGUF", None)])],
    },
    {
        "key": "curated/safetensors",
        "exts": ["safetensors"],
        "name_en": "Safetensors Neural Network Weights",
        "name_tr": "Safetensors Güvenli Yapay Zeka Tensör Dosyası",
        "full_name": "Hugging Face Safetensors",
        "desc_en": "Zero-copy, code-execution-safe tensor serialization format for storing deep learning model weights.",
        "desc_tr": "Derin öğrenme model ağırlıklarını rastgele kod çalıştırma riski olmadan sıfır kopyayla yükleyen tensör biçimi.",
        "developer": "Hugging Face",
        "mime": "application/x-safetensors",
        "container": "",
    },
    {
        "key": "curated/parquet",
        "exts": ["parquet"],
        "name_en": "Apache Parquet Columnar Data",
        "name_tr": "Apache Parquet Sütunsal Veri Tablosu",
        "full_name": "Apache Parquet",
        "desc_en": "Compressed columnar storage format optimized for fast analytical queries over large datasets.",
        "desc_tr": "Büyük veri kümeleri üzerinde hızlı analitik sorgular için sıkıştırılmış sütun tabanlı tablo biçimi.",
        "developer": "Apache Software Foundation",
        "mime": "application/vnd.apache.parquet",
        "container": "",
        "magic": [(92, [(0, 0, b"PAR1", None)])],
    },
    # --- Developer Packages, ZIP-Container Creative/CAD Formats & Disambiguated Extensions ---
    {
        "key": "curated/whl",
        "exts": ["whl"],
        "name_en": "Python Wheel Package",
        "name_tr": "Python Wheel Paketi",
        "full_name": "Python Built-Package Wheel (PEP 427)",
        "desc_en": "ZIP-format binary distribution package for Python libraries and native extensions installed by pip.",
        "desc_tr": "Python kütüphanelerini ve derlenmiş eklentileri pip ile hızlı kurmak için kullanılan ZIP tabanlı paket.",
        "developer": "Python Packaging Authority (PyPA)",
        "mime": "application/zip",
        "container": "zip",
    },
    {
        "key": "curated/egg",
        "exts": ["egg"],
        "name_en": "Python Egg Package",
        "name_tr": "Python Egg Paketi",
        "full_name": "Setuptools Python Egg Distribution",
        "desc_en": "Legacy setuptools ZIP distribution bundle containing Python bytecode, metadata, and resources.",
        "desc_tr": "Python modüllerini ve üst verilerini ZIP kapsayıcısında taşıyan setuptools dağıtım paketi.",
        "developer": "Setuptools / PyPA",
        "mime": "application/zip",
        "container": "zip",
    },
    {
        "key": "curated/nupkg",
        "exts": ["nupkg", "snupkg"],
        "name_en": "NuGet .NET Package",
        "name_tr": "NuGet .NET Kütüphane Paketi",
        "full_name": "NuGet Open Packaging Conventions Archive",
        "desc_en": "ZIP archive bundling compiled .NET assemblies, symbols, and a .nuspec manifest for NuGet.",
        "desc_tr": "Derlenmiş .NET kütüphanelerini ve .nuspec bildirimini içeren ZIP tabanlı NuGet paketi.",
        "developer": "Microsoft / .NET Foundation",
        "mime": "application/zip",
        "container": "zip",
    },
    {
        "key": "curated/vsix",
        "exts": ["vsix"],
        "name_en": "Visual Studio / VS Code Extension Package",
        "name_tr": "Visual Studio / VS Code Eklenti Paketi",
        "full_name": "Visual Studio Extension Installer (VSIX)",
        "desc_en": "Open Packaging Conventions ZIP package used to distribute extensions for VS Code and Visual Studio.",
        "desc_tr": "VS Code ve Visual Studio eklentilerini dağıtmak ve çevrimdışı kurmak için kullanılan ZIP paketi.",
        "developer": "Microsoft",
        "mime": "application/vsix",
        "container": "zip",
    },
    {
        "key": "curated/ipa",
        "exts": ["ipa"],
        "name_en": "iOS App Store Package",
        "name_tr": "iOS Uygulama Paketi",
        "full_name": "iOS App Store Package (IPA)",
        "desc_en": "Signed ZIP archive holding an iOS/iPadOS Mach-O app bundle under Payload/*.app.",
        "desc_tr": "iPhone ve iPad uygulama ikililerini Payload/*.app dizini altında taşıyan imzalı ZIP paketi.",
        "developer": "Apple",
        "mime": "application/octet-stream",
        "container": "zip",
    },
    {
        "key": "curated/msix",
        "exts": ["msix", "appx", "msixbundle", "appxbundle"],
        "name_en": "Windows MSIX / AppX Application Package",
        "name_tr": "Windows MSIX / AppX Uygulama Paketi",
        "full_name": "Windows App Package (MSIX / AppX)",
        "desc_en": "Signed ZIP-based modern Windows deployment container with AppxManifest.xml and block map.",
        "desc_tr": "Modern Windows uygulamalarını AppxManifest.xml ve blok doğrulama haritasıyla paketleyen imzalı ZIP kapsayıcısı.",
        "developer": "Microsoft",
        "mime": "application/msix",
        "container": "zip",
    },
    {
        "key": "curated/jar",
        "exts": ["jar", "war", "ear"],
        "name_en": "Java Archive Package",
        "name_tr": "Java Arşiv Paketi (JAR / WAR / EAR)",
        "full_name": "Java Archive (JAR)",
        "desc_en": "ZIP archive packaging compiled JVM class files, resources, and META-INF/MANIFEST.MF.",
        "desc_tr": "Derlenmiş JVM sınıf dosyalarını, kaynakları ve META-INF bildirimini birleştiren ZIP tabanlı Java paketi.",
        "developer": "Sun Microsystems / Oracle",
        "mime": "application/java-archive",
        "container": "zip",
    },
    {
        "key": "curated/xpi",
        "exts": ["xpi"],
        "name_en": "Mozilla Add-on Package",
        "name_tr": "Mozilla Eklenti Paketi (XPI)",
        "full_name": "Cross-Platform Install (XPI)",
        "desc_en": "Signed ZIP extension archive used by Firefox and Thunderbird add-ons.",
        "desc_tr": "Firefox ve Thunderbird tarayıcı/istemci eklentilerini dağıtan imzalı ZIP paketi.",
        "developer": "Mozilla",
        "mime": "application/x-xpinstall",
        "container": "zip",
    },
    {
        "key": "curated/npy",
        "exts": ["npy"],
        "name_en": "NumPy Array Data",
        "name_tr": "NumPy Dizi Verisi",
        "full_name": "NumPy N-Dimensional Array Binary (NPY)",
        "desc_en": "Binary array file storing a single NumPy tensor with exact dtype, byte order, and shape header.",
        "desc_tr": "Tek bir çok boyutlu NumPy dizisini veri tipi ve boyut başlığıyla saklayan ikili sayısal veri dosyası.",
        "developer": "NumPy Developers",
        "mime": "application/octet-stream",
        "container": "",
        "magic": [(92, [(0, 0, b"\x93NUMPY", None)])],
    },
    {
        "key": "curated/npz",
        "exts": ["npz"],
        "name_en": "NumPy Compressed Array Archive",
        "name_tr": "NumPy Sıkıştırılmış Dizi Arşivi",
        "full_name": "NumPy Zipped Archive (NPZ)",
        "desc_en": "ZIP container holding multiple named .npy tensor arrays saved via numpy.savez.",
        "desc_tr": "Birden fazla adlandırılmış .npy sayısal dizisini tek ZIP dosyasında tutan NumPy arşivi.",
        "developer": "NumPy Developers",
        "mime": "application/zip",
        "container": "zip",
    },
    {
        "key": "curated/pytorch",
        "exts": ["pt", "pth", "ckpt"],
        "name_en": "PyTorch Model & Tensor Checkpoint",
        "name_tr": "PyTorch Model ve Tensör Ağırlık Dosyası",
        "full_name": "PyTorch Serialized Checkpoint (PT / PTH)",
        "desc_en": "ZIP-packaged PyTorch state_dict, TorchScript archive, or pickled deep learning weights.",
        "desc_tr": "PyTorch derin öğrenme model ağırlıklarını veya TorchScript grafiğini tutan kayıt dosyası.",
        "developer": "PyTorch / Meta AI",
        "mime": "application/zip",
        "container": "zip",
    },
    {
        "key": "curated/ply",
        "exts": ["ply"],
        "name_en": "Polygon 3D Mesh (Stanford PLY)",
        "name_tr": "PLY 3B Poligon Ağ Modeli",
        "full_name": "Polygon File Format / Stanford Triangle Format (PLY)",
        "desc_en": "ASCII or binary 3D mesh and point-cloud format storing vertices, faces, normals, and colors.",
        "desc_tr": "3B tarayıcı nokta bulutlarını ve poligon yüzeylerini ASCII veya ikili biçimde saklayan model dosyası.",
        "developer": "Stanford Computer Graphics Laboratory",
        "mime": "model/ply",
        "container": "",
        "magic": [(88, [(0, 0, b"ply\n", None)])],
    },
    {
        "key": "curated/3mf",
        "exts": ["3mf"],
        "name_en": "3D Manufacturing Format Model",
        "name_tr": "3MF Üç Boyutlu Baskı Modeli",
        "full_name": "3D Manufacturing Format (3MF)",
        "desc_en": "ZIP-packaged XML 3D printing model storing meshes, materials, colors, and print tickets.",
        "desc_tr": "3B yazıcılar için ağ geometrisi, malzeme, renk ve baskı ayarlarını ZIP içinde tutan model biçimi.",
        "developer": "3MF Consortium",
        "mime": "model/3mf",
        "container": "zip",
    },
    {
        "key": "curated/fcstd",
        "exts": ["fcstd"],
        "name_en": "FreeCAD 3D Parametric Document",
        "name_tr": "FreeCAD 3B Parametrik Tasarım Dosyası",
        "full_name": "FreeCAD Standard Document (FCStd)",
        "desc_en": "ZIP container holding parametric CAD feature trees (Document.xml), BREP shapes, and thumbnails.",
        "desc_tr": "Parametrik CAD unsur ağacını, BREP katı geometrilerini ve önizleme resmini içeren ZIP tabanlı FreeCAD belgesi.",
        "developer": "FreeCAD Project",
        "mime": "application/x-extension-fcstd",
        "container": "zip",
    },
    {
        "key": "curated/kra",
        "exts": ["kra"],
        "name_en": "Krita Painting Document",
        "name_tr": "Krita Çizim ve Boyama Belgesi",
        "full_name": "Krita Document Archive (KRA)",
        "desc_en": "ZIP-packaged digital painting storing layers, brushes, color profiles, and mergedimage.png.",
        "desc_tr": "Katmanları, fırça ayarlarını, renk profillerini ve birleşik önizlemeyi ZIP içinde saklayan Krita çizimi.",
        "developer": "KDE / Krita Foundation",
        "mime": "application/x-krita",
        "container": "zip",
    },
    {
        "key": "curated/ora",
        "exts": ["ora"],
        "name_en": "OpenRaster Layered Image",
        "name_tr": "OpenRaster Katmanlı Görsel",
        "full_name": "OpenRaster Interchange Archive (ORA)",
        "desc_en": "Open ZIP container for exchanging multi-layer raster artwork between painting tools.",
        "desc_tr": "Çizim programları arasında çok katmanlı görselleri taşımak için kullanılan açık ZIP kapsayıcısı.",
        "developer": "freedesktop.org / Create Project",
        "mime": "image/openraster",
        "container": "zip",
    },
    {
        "key": "curated/sketch",
        "exts": ["sketch"],
        "name_en": "Sketch UI Design Document",
        "name_tr": "Sketch Arayüz Tasarım Belgesi",
        "full_name": "Sketch Design Archive",
        "desc_en": "ZIP archive storing JSON vector artboards, symbols, embedded images, and preview renders.",
        "desc_tr": "Vektörel çalışma yüzeylerini, bileşenleri ve önizleme görsellerini ZIP içinde tutan Sketch tasarım dosyası.",
        "developer": "Sketch B.V.",
        "mime": "application/zip",
        "container": "zip",
    },
    {
        "key": "curated/procreate",
        "exts": ["procreate"],
        "name_en": "Procreate Illustration Document",
        "name_tr": "Procreate Dijital Çizim Belgesi",
        "full_name": "Procreate Silica Document",
        "desc_en": "ZIP container holding tiled layer chunks, time-lapse video segments, and QuickLook thumbnail.",
        "desc_tr": "Katman karolarını, hızlandırılmış çizim kaydını ve QuickLook önizlemesini tutan ZIP tabanlı Procreate dosyası.",
        "developer": "Savage Interactive",
        "mime": "application/zip",
        "container": "zip",
    },
    {
        "key": "curated/xmind",
        "exts": ["xmind"],
        "name_en": "XMind Mind Map Workbook",
        "name_tr": "XMind Zihin Haritası Belgesi",
        "full_name": "XMind Workbook Archive",
        "desc_en": "ZIP container storing mind-map sheets (content.json / content.xml), attachments, and thumbnails.",
        "desc_tr": "Zihin haritası dallarını, ekleri ve küçük önizleme görselini ZIP yapısında saklayan XMind belgesi.",
        "developer": "XMind Ltd.",
        "mime": "application/vnd.xmind.workbook",
        "container": "zip",
    },
    {
        "key": "curated/affinity",
        "exts": ["afphoto", "afdesign", "afpub"],
        "name_en": "Affinity Creative Document",
        "name_tr": "Affinity Tasarım / Fotoğraf / Yayıncılık Belgesi",
        "full_name": "Serif Affinity Unified Document (AFPHOTO / AFDESIGN / AFPUB)",
        "desc_en": "Unified binary document format shared across Affinity Photo, Designer, and Publisher with embedded PNG previews.",
        "desc_tr": "Affinity Photo, Designer ve Publisher'ın ortak kullandığı, gömülü PNG önizlemeli ikili tasarım dosyası.",
        "developer": "Serif / Canva",
        "mime": "application/octet-stream",
        "container": "",
        "magic": [(90, [(0, 0, b"\x00\xffKA", None)])],
    },
    {
        "key": "curated/cbz",
        "exts": ["cbz"],
        "name_en": "Comic Book ZIP Archive",
        "name_tr": "Çizgi Roman ZIP Arşivi (CBZ)",
        "full_name": "Comic Book ZIP Archive (CBZ)",
        "desc_en": "Ordered ZIP archive of page images and optional ComicInfo.xml metadata for digital comics.",
        "desc_tr": "Sıralı sayfa görsellerini ve isteğe bağlı ComicInfo.xml üst verisini barındıran çizgi roman ZIP arşivi.",
        "developer": "Comic Reader Community",
        "mime": "application/vnd.comicbook+zip",
        "container": "zip",
    },
    {
        "key": "curated/kmz",
        "exts": ["kmz"],
        "name_en": "Compressed KML Geographic Map",
        "name_tr": "Sıkıştırılmış KML Coğrafi Harita Paketi (KMZ)",
        "full_name": "Keyhole Markup Language Zipped (KMZ)",
        "desc_en": "ZIP archive bundling a root doc.kml geographic annotation file together with icons and overlays.",
        "desc_tr": "Ana doc.kml harita katmanı ile simge ve yer kaplamalarını tek ZIP içinde toplayan coğrafi veri paketi.",
        "developer": "Keyhole / Google / OGC",
        "mime": "application/vnd.google-earth.kmz",
        "container": "zip",
    },
    {
        "key": "curated/mcpack",
        "exts": ["mcpack", "mcaddon", "mcworld"],
        "name_en": "Minecraft Bedrock Package",
        "name_tr": "Minecraft Bedrock Kaynak / Dünya Paketi",
        "full_name": "Minecraft Bedrock Add-On / World Archive",
        "desc_en": "ZIP archive containing resource packs, behavior add-ons, or LevelDB worlds for Minecraft Bedrock.",
        "desc_tr": "Minecraft Bedrock sürümü için doku/davranış paketlerini veya dünya kayıtlarını taşıyan ZIP arşivi.",
        "developer": "Mojang Studios / Microsoft",
        "mime": "application/zip",
        "container": "zip",
    },
    {
        "key": "curated/love",
        "exts": ["love"],
        "name_en": "LÖVE 2D Game Archive",
        "name_tr": "LÖVE 2D Oyun Paketi",
        "full_name": "LÖVE Lua Game Distribution Archive",
        "desc_en": "ZIP archive holding main.lua, sprites, shaders, and audio assets executed by the LÖVE 2D engine.",
        "desc_tr": "LÖVE 2D oyun motorunun doğrudan çalıştırdığı main.lua kodu, görsel ve ses varlıklarını içeren ZIP paketi.",
        "developer": "LÖVE Development Team",
        "mime": "application/x-love-game",
        "container": "zip",
    },
    {
        "key": "curated/vhd",
        "exts": ["vhd"],
        "name_en": "Virtual Hard Disk Image (or VHDL Source)",
        "name_tr": "Sanal Sabit Disk İmajı (VHD) / VHDL Kaynak Kodu",
        "full_name": "Microsoft Virtual Hard Disk (VHD)",
        "desc_en": "Hyper-V / Virtual PC disk image with 'conectix' footer/header (also used for VHDL hardware description source).",
        "desc_tr": "Hyper-V sanal makine disk imajı ('conectix' imzalı); metin dosyalarında VHDL donanım tanımlama kodu için de kullanılır.",
        "developer": "Connectix / Microsoft",
        "mime": "application/x-vhd",
        "container": "",
        "magic": [(85, [(0, 0, b"conectix", None)])],
    },
    {
        "key": "curated/vhdx",
        "exts": ["vhdx"],
        "name_en": "Hyper-V Virtual Hard Disk v2",
        "name_tr": "Hyper-V Sanal Sabit Disk İmajı (VHDX)",
        "full_name": "Hyper-V Virtual Hard Disk v2 (VHDX)",
        "desc_en": "Resilient 64-TiB-capable Hyper-V virtual disk format with journaled metadata and block allocation table.",
        "desc_tr": "64 TiB kapasiteye ve günlüklenmiş üst veri korumasına sahip ikinci nesil Hyper-V sanal disk imajı.",
        "developer": "Microsoft",
        "mime": "application/x-vhdx",
        "container": "",
        "magic": [(92, [(0, 0, b"vhdxfile", None)])],
    },
    {
        "key": "curated/r",
        "exts": ["r", "rdata", "rds"],
        "name_en": "R Statistical Script",
        "name_tr": "R İstatistik ve Veri Bilimi Betiği",
        "full_name": "R Programming Language Source File",
        "desc_en": "Source script written in the R language for statistical computing, modeling, and data visualization.",
        "desc_tr": "İstatistiksel hesaplama, veri analizi ve görselleştirme için R dilinde yazılmış kaynak betik.",
        "developer": "R Core Team / R Foundation",
        "mime": "text/x-r-source",
        "container": "text",
    },
    {
        "key": "curated/sol",
        "exts": ["sol"],
        "name_en": "Solidity Smart Contract Source",
        "name_tr": "Solidity Akıllı Sözleşme Kaynak Kodu",
        "full_name": "Solidity EVM Smart Contract Source",
        "desc_en": "Object-oriented smart contract source code compiled to Ethereum Virtual Machine (EVM) bytecode.",
        "desc_tr": "Ethereum Sanal Makinesi (EVM) bayt koduna derlenen Solidity akıllı sözleşme kaynak dosyası.",
        "developer": "Ethereum Foundation / Solidity Team",
        "mime": "text/x-solidity",
        "container": "text",
    },
    {
        "key": "curated/man1",
        "exts": ["1"],
        "name_en": "Unix Manual Page (Section 1)",
        "name_tr": "Unix Kılavuz Sayfası (Bölüm 1 - Komutlar)",
        "full_name": "troff / mandoc Unix Manual Page",
        "desc_en": "Section 1 Unix/Linux man page documenting user commands and CLI utilities in roff/mdoc markup.",
        "desc_tr": "Kullanıcı komutlarını ve uçbirim araçlarını roff/mdoc biçiminde belgeleyen Unix/Linux man kılavuz sayfası.",
        "developer": "Bell Labs / Unix & Linux Projects",
        "mime": "application/x-troff-man",
        "container": "text",
    },
    {
        "key": "curated/tbz2",
        "exts": ["tbz2", "tbz"],
        "name_en": "Bzip2-Compressed TAR Archive",
        "name_tr": "Bzip2 ile Sıkıştırılmış TAR Arşivi",
        "full_name": "TAR Archive Compressed with Bzip2 (TBZ2)",
        "desc_en": "POSIX tar archive compressed as a single stream with Burrows-Wheeler bzip2 compression.",
        "desc_tr": "Burrows-Wheeler tabanlı bzip2 algoritmasıyla sıkıştırılmış POSIX tar dosya arşivi.",
        "developer": "Julian Seward / GNU & BSD",
        "mime": "application/x-bzip-compressed-tar",
        "container": "",
        "magic": [(85, [(0, 0, b"BZh", None)])],
    },
]


class StringPool:
    def __init__(self) -> None:
        self.index: dict[str, int] = {"": 0}
        self.items: list[bytes] = [b""]

    def intern(self, s: str) -> int:
        if not s:
            return 0
        s = s.strip()
        if not s:
            return 0
        existing = self.index.get(s)
        if existing is not None:
            return existing
        raw = s.encode("utf-8")
        if len(raw) > 65535:
            raw = raw[:65535]
        idx = len(self.items)
        self.items.append(raw)
        self.index[s] = idx
        return idx

    def pack(self) -> bytes:
        blob = bytearray()
        table = bytearray()
        for raw in self.items:
            off = len(blob)
            blob.extend(raw)
            table.extend(struct.pack("<IH", off, len(raw)))
        out = bytearray()
        out.extend(struct.pack("<I", len(blob)))
        out.extend(blob)
        out.extend(struct.pack("<I", len(self.items)))
        out.extend(table)
        return bytes(out)


def main() -> None:
    formats, ext_to_key, name_to_key, magic_rules = load_freedesktop()
    print(
        f"Loaded freedesktop: {len(formats)} formats, {len(ext_to_key)} extensions, "
        f"{len(name_to_key)} exact names, {len(magic_rules)} magic rules"
    )

    wd_rows = fetch_wikidata()
    print(f"Fetched Wikidata rows: {len(wd_rows)}")

    # Count Wikidata BOF magic occurrences so shared container prefixes (PK.., <?xml, OLE2)
    # are never misassigned to a random subtype.
    wd_magic_counts: dict[tuple[int, bytes], int] = {}
    existing_magic_prefixes = {
        (c[0], c[2][:4]) for _k, _p, clauses in magic_rules for c in clauses if len(c[2]) >= 4
    }
    for row in wd_rows:
        mraw = row.get("magicSample", {}).get("value", "").strip()
        cl = parse_pronom_bof(mraw) if mraw else None
        if cl:
            sig = (cl[0], cl[2])
            wd_magic_counts[sig] = wd_magic_counts.get(sig, 0) + 1

    def unique_wd_clause(magic_raw: str) -> tuple[int, int, bytes, bytes | None] | None:
        if not magic_raw:
            return None
        cl = parse_pronom_bof(magic_raw)
        if not cl:
            return None
        if wd_magic_counts.get((cl[0], cl[2]), 0) != 1:
            return None
        if (cl[0], cl[2][:4]) in existing_magic_prefixes:
            return None
        return cl

    for row in wd_rows:
        raw_exts = row.get("exts", {}).get("value", "")
        exts = []
        for piece in raw_exts.split("|"):
            ce = clean_ext(piece)
            if ce and ce not in exts:
                exts.append(ce)
        if not exts:
            continue

        en_label = clean_label(row.get("enLabel", {}).get("value", ""))
        tr_label = clean_label(row.get("trLabel", {}).get("value", ""))
        en_desc = clean_desc(row.get("enDesc", {}).get("value", ""))
        tr_desc = clean_desc(row.get("trDesc", {}).get("value", ""))
        dev = clean_label(row.get("dev", {}).get("value", ""))
        mime = row.get("mimeSample", {}).get("value", "").strip()
        magic_raw = row.get("magicSample", {}).get("value", "").strip()

        if not en_label and not tr_label:
            continue
        # Skip low-signal rows whose label is purely identical to the raw extension with no description/developer/mime
        if (
            en_label.lower().lstrip(".") == exts[0]
            and not en_desc
            and not tr_desc
            and not dev
            and not mime
        ):
            continue

        # Enrich existing freedesktop format if one already owns the primary extension or MIME
        existing_key = None
        if mime and mime in formats:
            existing_key = mime
        else:
            for e in exts:
                if e in ext_to_key:
                    existing_key = ext_to_key[e]
                    break

        if existing_key is not None:
            rec = formats[existing_key]
            if dev and not rec["developer"]:
                rec["developer"] = dev
            if en_desc and not rec["desc_en"]:
                rec["desc_en"] = en_desc
            if tr_desc and not rec["desc_tr"]:
                rec["desc_tr"] = tr_desc
            if tr_label and not rec["name_tr"]:
                rec["name_tr"] = tr_label
            for e in exts:
                ext_to_key.setdefault(e, existing_key)
                if e not in rec["exts"]:
                    rec["exts"].append(e)
            cl = unique_wd_clause(magic_raw)
            if cl:
                magic_rules.append((existing_key, 35, [cl]))
        else:
            item_id = row["item"]["value"].rsplit("/", 1)[-1]
            key = f"wd/{item_id}"
            container = MIME_TO_CONTAINER.get(mime, "")
            if not container and mime.endswith("+zip"):
                container = "zip"
            elif not container and mime.endswith("+xml"):
                container = "xml"
            formats[key] = {
                "ext": exts[0],
                "exts": exts,
                "name_en": en_label or tr_label,
                "name_tr": tr_label,
                "full_name": "",
                "desc_en": en_desc,
                "desc_tr": tr_desc,
                "developer": dev,
                "mime": mime,
                "container": container,
            }
            for e in exts:
                ext_to_key.setdefault(e, key)
            cl = unique_wd_clause(magic_raw)
            if cl:
                magic_rules.append((key, 35, [cl]))

    # Apply high-precision curated overlay (Android, ROMs, Turkish official, CAD/AI).
    # Only merge into an existing record when its primary extension matches `cur["exts"][0]`
    # so distinct extensions (e.g. `.xapk` vs `.apk`) never overwrite each other.
    for cur in CURATED_FORMATS:
        key = cur["key"]
        target_key = key
        if cur["exts"]:
            primary = cur["exts"][0]
            old_key = ext_to_key.get(primary)
            if old_key and formats.get(old_key, {}).get("ext") == primary:
                target_key = old_key
        rec = formats.get(
            target_key,
            {
                "ext": cur["exts"][0] if cur["exts"] else "",
                "exts": list(cur["exts"]),
                "name_en": "",
                "name_tr": "",
                "full_name": "",
                "desc_en": "",
                "desc_tr": "",
                "developer": "",
                "mime": "",
                "container": "",
            },
        )
        if cur["exts"] and not rec["ext"]:
            rec["ext"] = cur["exts"][0]
        rec["name_en"] = cur["name_en"]
        rec["name_tr"] = cur["name_tr"]
        rec["full_name"] = cur.get("full_name", rec["full_name"])
        rec["desc_en"] = cur["desc_en"]
        rec["desc_tr"] = cur["desc_tr"]
        rec["developer"] = cur["developer"]
        if cur.get("mime"):
            rec["mime"] = cur["mime"]
        if cur.get("container"):
            rec["container"] = cur["container"]
        formats[target_key] = rec
        for e in cur["exts"]:
            ext_to_key[e] = target_key
        for nm in cur.get("names", []):
            name_to_key[nm.lower()] = target_key
        for prio, clauses in cur.get("magic", []):
            magic_rules.append((target_key, prio, clauses))

    # Assign dense u16 indices to formats actually referenced by ext, filename, or magic
    referenced_keys: list[str] = []
    seen_keys: set[str] = set()
    for k in list(ext_to_key.values()) + list(name_to_key.values()) + [m[0] for m in magic_rules]:
        if k in formats and k not in seen_keys:
            seen_keys.add(k)
            referenced_keys.append(k)

    assert len(referenced_keys) < 65535, f"too many formats: {len(referenced_keys)}"
    key_to_idx = {k: i for i, k in enumerate(referenced_keys)}

    pool = StringPool()
    fmt_records = bytearray()
    for k in referenced_keys:
        r = formats[k]
        c_ext = pool.intern(r["ext"])
        n_en = pool.intern(r["name_en"])
        n_tr = pool.intern(r["name_tr"])
        full = pool.intern(r["full_name"] if r["full_name"] != r["name_en"] else "")
        d_en = pool.intern(r["desc_en"])
        d_tr = pool.intern(r["desc_tr"])
        dev = pool.intern(r["developer"])
        mime = pool.intern(r["mime"])
        cont = CONTAINER_IDS.get(r["container"], 0)
        fmt_records.extend(struct.pack("<IIIIIIIIB", c_ext, n_en, n_tr, full, d_en, d_tr, dev, mime, cont))

    sorted_exts = sorted((ext, key_to_idx[k]) for ext, k in ext_to_key.items() if k in key_to_idx)
    ext_records = bytearray()
    for ext, fidx in sorted_exts:
        ext_records.extend(struct.pack("<IH", pool.intern(ext), fidx))

    sorted_names = sorted((nm, key_to_idx[k]) for nm, k in name_to_key.items() if k in key_to_idx)
    name_records = bytearray()
    for nm, fidx in sorted_names:
        name_records.extend(struct.pack("<IH", pool.intern(nm), fidx))

    # Deduplicate and sort magic rules by (priority DESC, total_pat_bytes DESC)
    dedup_magic: list[tuple[int, int, int, list]] = []
    seen_magic: set[bytes] = set()
    for k, prio, clauses in magic_rules:
        if k not in key_to_idx:
            continue
        fidx = key_to_idx[k]
        clauses = clauses[:2]
        sig_key = struct.pack("<HB", fidx, len(clauses)) + b"".join(
            struct.pack("<HH", c[0], c[1]) + c[2] + (c[3] or b"") for c in clauses
        )
        if sig_key in seen_magic:
            continue
        seen_magic.add(sig_key)
        spec = sum(len(c[2]) for c in clauses) + (10 if len(clauses) > 1 else 0)
        dedup_magic.append((prio, spec, fidx, clauses))

    dedup_magic.sort(key=lambda x: (-x[0], -x[1], x[2]))
    magic_records = bytearray()
    for prio, _spec, fidx, clauses in dedup_magic:
        magic_records.extend(struct.pack("<HBB", fidx, prio, len(clauses)))
        for off, rng, pat, mask in clauses:
            magic_records.extend(struct.pack("<HHB", off, rng, len(pat)))
            magic_records.extend(pat)
            if mask is not None:
                magic_records.append(1)
                magic_records.extend(mask)
            else:
                magic_records.append(0)

    raw_catalog = bytearray(b"SFT1")
    raw_catalog.extend(pool.pack())
    raw_catalog.extend(struct.pack("<I", len(referenced_keys)))
    raw_catalog.extend(fmt_records)
    raw_catalog.extend(struct.pack("<I", len(sorted_exts)))
    raw_catalog.extend(ext_records)
    raw_catalog.extend(struct.pack("<I", len(sorted_names)))
    raw_records_names = name_records
    raw_catalog.extend(raw_records_names)
    raw_catalog.extend(struct.pack("<I", len(dedup_magic)))
    raw_catalog.extend(magic_records)

    compressor = zlib.compressobj(level=9, wbits=-15)
    compressed = compressor.compress(bytes(raw_catalog)) + compressor.flush()

    OUT_PATH.parent.mkdir(parents=True, exist_ok=True)
    OUT_PATH.write_bytes(compressed)
    print(
        f"Wrote {OUT_PATH}:\n"
        f"  formats:     {len(referenced_keys)}\n"
        f"  extensions:  {len(sorted_exts)}\n"
        f"  exact names: {len(sorted_names)}\n"
        f"  magic rules: {len(dedup_magic)}\n"
        f"  raw size:    {len(raw_catalog):,} bytes\n"
        f"  deflate:     {len(compressed):,} bytes ({len(compressed)/1024:.1f} KiB)"
    )


if __name__ == "__main__":
    main()
