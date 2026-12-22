//! Certificates and what carries them, as a flow: an X.509 certificate,
//! in DER or PEM, a bundle of them, a PKCS#7 chain, a PKCS#12 key store, a
//! signing request, a revocation list. Who it names and who vouched for it,
//! until when, for which names and uses, its key, its fingerprints.
//!
//! **A private key is described, never shown**: its kind and size, and
//! whether a password seals it. A key store's sealed parts stay sealed —
//! nothing here takes a password.

use scour_flow::{Align, Flow};

use crate::build::Builder;
use crate::der::{self, BIT_STRING, INTEGER, SEQUENCE, SET, Tlv};
use crate::facts::{Facts, hex, listed, utc};

/// Certificates drawn in full; past these, a bundle's are only listed.
const MOST_DRAWN: usize = 12;
/// PEM blocks read at most.
const MOST_BLOCKS: usize = 2_000;

/// What the file in `bytes` holds.
pub fn flow(bytes: &[u8]) -> Result<Flow, String> {
    let mut found = Found::default();
    if let Some(blocks) = pem(bytes) {
        for (label, headers, der) in blocks.into_iter().take(MOST_BLOCKS) {
            found.armored(&label, &headers, &der);
        }
    } else {
        found.unarmored(bytes);
    }
    if found.is_empty() {
        return Err("no certificate or key in it".into());
    }
    Ok(found.draw())
}

#[derive(Default)]
struct Found {
    certs: Vec<Cert>,
    /// What else there is, each a heading and its facts.
    notes: Vec<(String, Facts)>,
}

impl Found {
    fn is_empty(&self) -> bool {
        self.certs.is_empty() && self.notes.is_empty()
    }

    fn armored(&mut self, label: &str, headers: &[String], der: &[u8]) {
        let sealed = headers.iter().any(|h| h.contains("ENCRYPTED"));
        match label {
            "CERTIFICATE" | "TRUSTED CERTIFICATE" | "X509 CERTIFICATE" => {
                if let Some(c) = Cert::read(der) {
                    self.certs.push(c);
                }
            }
            "CERTIFICATE REQUEST" | "NEW CERTIFICATE REQUEST" => self.request(der),
            "X509 CRL" => self.revoked(der),
            "PKCS7" | "CMS" => self.chain(der),
            "PRIVATE KEY" => self.pkcs8(der),
            "ENCRYPTED PRIVATE KEY" => self.sealed_pkcs8(der),
            "RSA PRIVATE KEY" | "EC PRIVATE KEY" | "DSA PRIVATE KEY" => {
                self.bare_key(label, der, sealed);
            }
            "OPENSSH PRIVATE KEY" => self.openssh(der),
            "PUBLIC KEY" => self.public(der, key_of(der).unwrap_or_else(|| "not read".into())),
            "RSA PUBLIC KEY" => {
                let mut f = Facts::default();
                let bits = der::read(der).and_then(|(s, _)| s.children().first().map(Tlv::bits));
                f.put("Kind", format!("RSA, {} bits", bits.unwrap_or(0)));
                self.notes.push(("Public key".into(), f));
            }
            other => {
                let mut f = Facts::default();
                f.put("Size", format!("{} bytes", scour_mesh::grouped(der.len())));
                self.notes.push((sentence(other), f));
            }
        }
    }

    /// DER with nothing to say what it is: tried as each in turn.
    fn unarmored(&mut self, der: &[u8]) {
        if let Some(c) = Cert::read(der) {
            self.certs.push(c);
        } else if is_content(der, "1.2.840.113549.1.7.2") {
            self.chain(der);
        } else if is_pfx(der) {
            self.store(der);
        } else if request_info(der).is_some() {
            self.request(der);
        } else if crl_info(der).is_some() {
            self.revoked(der);
        } else if pkcs8_alg(der).is_some() {
            self.pkcs8(der);
        } else if let Some(kind) = key_of(der).filter(|_| is_public_key(der)) {
            self.public(der, kind);
        }
    }

    fn public(&mut self, der: &[u8], kind: String) {
        let mut f = Facts::default();
        f.put("Kind", kind);
        f.put("SHA-256", hex(&crate::digest::sha256(der), ":"));
        self.notes.push(("Public key".into(), f));
    }

    /// A PKCS#7 signed message's certificates: a chain, or a signature's.
    fn chain(&mut self, der: &[u8]) {
        let Some(signed) = content(der) else { return };
        let mut f = Facts::default();
        let mut certs = 0;
        let mut signers = 0;
        for c in signed.children() {
            match c.tag {
                0xa0 => {
                    for x in c.children() {
                        if let Some(cert) = Cert::read(x.whole) {
                            self.certs.push(cert);
                            certs += 1;
                        }
                    }
                }
                0xa1 => f.put("Revocation lists", c.children().len().to_string()),
                SET if !c.children().is_empty() && c.children()[0].is(SEQUENCE) => {
                    // The signers' set is the last; the digest algorithms' the first.
                    signers = c.children().len();
                }
                _ => {}
            }
        }
        f.put("Certificates", certs.to_string());
        if signers > 0 {
            f.put("Signers", signers.to_string());
        }
        self.notes.insert(0, ("PKCS#7 signed data".into(), f));
    }

    /// A PKCS#12 key store: the parts it keeps open, read; those sealed with
    /// a password, counted and named by how they are sealed.
    fn store(&mut self, der: &[u8]) {
        let mut f = Facts::default();
        f.put("Format", "PKCS#12 key store");
        let Some((pfx, _)) = der::read(der) else {
            return;
        };
        let parts = pfx.children();
        let mut open = 0;
        let mut sealed: Vec<String> = Vec::new();
        let mut keys: Vec<String> = Vec::new();
        let certs_before = self.certs.len();
        if let Some(data) = parts.get(1).and_then(|ci| data_of(ci.whole))
            && let Some((safe, _)) = der::read(&data)
        {
            for ci in safe.children() {
                let kind = ci.children().first().and_then(Tlv::oid);
                match kind.as_deref() {
                    Some("1.2.840.113549.1.7.1") => {
                        open += 1;
                        if let Some(bags) = data_of(ci.whole) {
                            self.bags(&bags, &mut keys);
                        }
                    }
                    Some("1.2.840.113549.1.7.6") => {
                        sealed.push(sealed_with(&ci).unwrap_or_else(|| "a password".into()));
                    }
                    Some("1.2.840.113549.1.7.3") => sealed.push("a recipient's key".into()),
                    _ => {}
                }
            }
        }
        let read = self.certs.len() - certs_before;
        f.put("Open parts", open.to_string());
        if !sealed.is_empty() {
            f.put(
                "Sealed parts",
                format!("{}, with {}", sealed.len(), sealed.join("; ")),
            );
        }
        f.put("Certificates read", read.to_string());
        for k in keys {
            f.put("Private key", k);
        }
        if let Some(mac) = parts.get(2) {
            let m = mac.children();
            let alg = m
                .first()
                .and_then(|d| {
                    d.children()
                        .first()
                        .and_then(|a| a.children().first().and_then(Tlv::oid))
                })
                .map(|o| name_of(&o));
            let rounds = m.get(2).and_then(Tlv::number).unwrap_or(1);
            if let Some(alg) = alg {
                f.put(
                    "Integrity",
                    format!(
                        "HMAC-{alg}, {} iterations",
                        scour_mesh::grouped(rounds as usize)
                    ),
                );
            }
        }
        self.notes.insert(0, ("Key store".into(), f));
    }

    /// A store's open bags: certificates read, keys described.
    fn bags(&mut self, der: &[u8], keys: &mut Vec<String>) {
        let Some((contents, _)) = der::read(der) else {
            return;
        };
        for bag in contents.children() {
            let c = bag.children();
            let (Some(id), Some(value)) = (c.first().and_then(Tlv::oid), c.get(1)) else {
                continue;
            };
            let friendly = c.get(2).and_then(friendly_name);
            let inner = value.inner();
            match id.as_str() {
                "1.2.840.113549.1.12.10.1.3" => {
                    let der = inner
                        .and_then(|cb| cb.children().get(1).and_then(Tlv::inner))
                        .and_then(|o| o.octets());
                    if let Some(mut cert) = der.as_deref().and_then(Cert::read) {
                        cert.friendly = friendly;
                        self.certs.push(cert);
                    }
                }
                "1.2.840.113549.1.12.10.1.1" => {
                    let kind = inner.and_then(|k| pkcs8_alg(k.whole));
                    keys.push(named(
                        kind.unwrap_or_else(|| "kind not read".into()),
                        friendly,
                        false,
                    ));
                }
                "1.2.840.113549.1.12.10.1.2" => {
                    let how = inner.and_then(|k| k.children().first().map(alg_name));
                    keys.push(named(
                        format!("sealed with {}", how.unwrap_or_else(|| "a password".into())),
                        friendly,
                        true,
                    ));
                }
                _ => {}
            }
        }
    }

    fn pkcs8(&mut self, der: &[u8]) {
        let mut f = Facts::default();
        f.put("Kind", pkcs8_alg(der).unwrap_or_else(|| "not read".into()));
        f.put("Sealed", "no: anyone who has the file has the key");
        self.private(f);
    }

    fn sealed_pkcs8(&mut self, der: &[u8]) {
        let mut f = Facts::default();
        let how = der::read(der).and_then(|(s, _)| s.children().first().map(alg_name));
        f.put(
            "Sealed",
            format!("with {}", how.unwrap_or_else(|| "a password".into())),
        );
        self.private(f);
    }

    /// OpenSSL's older keys, RSA's, EC's or DSA's own structure.
    fn bare_key(&mut self, label: &str, der: &[u8], sealed: bool) {
        let mut f = Facts::default();
        let fields = der::read(der)
            .map(|(s, _)| s.children())
            .unwrap_or_default();
        let kind = match label {
            "RSA PRIVATE KEY" if !sealed => {
                format!("RSA, {} bits", fields.get(1).map_or(0, Tlv::bits))
            }
            "RSA PRIVATE KEY" => "RSA".into(),
            "EC PRIVATE KEY" => {
                let curve = fields
                    .iter()
                    .find(|t| t.tag == 0xa0)
                    .and_then(Tlv::inner)
                    .and_then(|o| o.oid())
                    .map(|o| name_of(&o));
                format!("EC{}", curve.map(|c| format!(", {c}")).unwrap_or_default())
            }
            _ => "DSA".into(),
        };
        f.put("Kind", kind);
        f.put(
            "Sealed",
            if sealed {
                "with a password"
            } else {
                "no: anyone who has the file has the key"
            },
        );
        self.private(f);
    }

    /// OpenSSH's own: its kind from the public half, and how it is sealed.
    fn openssh(&mut self, b: &[u8]) {
        let mut f = Facts::default();
        let Some(rest) = b.strip_prefix(b"openssh-key-v1\0") else {
            return;
        };
        let mut r = Ssh(rest);
        let cipher = r.text().unwrap_or_default();
        let kdf = r.text().unwrap_or_default();
        r.bytes();
        let count = r.u32().unwrap_or(0);
        let mut kind = String::new();
        if let Some(public) = r.bytes() {
            let mut p = Ssh(public);
            let t = p.text().unwrap_or_default();
            kind = match t.as_str() {
                "ssh-rsa" => {
                    p.bytes();
                    let n = p.bytes().unwrap_or_default();
                    let bits = Tlv {
                        tag: INTEGER,
                        body: n,
                        whole: &[],
                    }
                    .bits();
                    format!("RSA, {bits} bits")
                }
                "ssh-ed25519" => "Ed25519".into(),
                t if t.starts_with("ecdsa-sha2-") => {
                    format!("ECDSA, {}", t.trim_start_matches("ecdsa-sha2-"))
                }
                t => t.to_owned(),
            };
            f.put("Public key SHA-256", ssh_fingerprint(public));
        }
        f.0.insert(0, ("Kind".into(), kind));
        if count > 1 {
            f.put("Keys", count.to_string());
        }
        f.put(
            "Sealed",
            if cipher == "none" {
                "no: anyone who has the file has the key".to_owned()
            } else {
                format!("with a passphrase ({cipher}, {kdf})")
            },
        );
        self.private(f);
    }

    fn private(&mut self, mut f: Facts) {
        f.put("Shown", "no: a private key is described here, never shown");
        self.notes.push(("Private key".into(), f));
    }

    fn request(&mut self, der: &[u8]) {
        let Some(info) = request_info(der) else {
            return;
        };
        let c = info.children();
        let mut f = Facts::default();
        f.put("Subject", c.get(1).map(dn).unwrap_or_default());
        f.put(
            "Key",
            c.get(2).and_then(|k| key_of(k.whole)).unwrap_or_default(),
        );
        // Asked-for extensions: the names it should cover.
        if let Some(attrs) = c.get(3) {
            for a in attrs.children() {
                let ac = a.children();
                if ac.first().and_then(Tlv::oid).as_deref() == Some("1.2.840.113549.1.9.14")
                    && let Some(exts) = ac.get(1).and_then(|s| s.children().into_iter().next())
                {
                    let mut probe = Cert::default();
                    probe.extensions(&exts);
                    f.put("Names", probe.names.join("\n"));
                }
            }
        }
        let outer = der::read(der)
            .map(|(s, _)| s.children())
            .unwrap_or_default();
        f.put("Signature", outer.get(1).map(alg_name).unwrap_or_default());
        self.notes.push(("Certificate signing request".into(), f));
    }

    fn revoked(&mut self, der: &[u8]) {
        let Some(info) = crl_info(der) else { return };
        let mut c = info.children().into_iter().peekable();
        if c.peek().is_some_and(|t| t.is(INTEGER)) {
            c.next();
        }
        let alg = c.next();
        let issuer = c.next();
        let this = c.next().and_then(|t| t.time());
        let next = c.peek().and_then(Tlv::time);
        if next.is_some() {
            c.next();
        }
        let revoked = c
            .next()
            .filter(|t| t.is(SEQUENCE))
            .map_or(0, |t| t.children().len());
        let mut f = Facts::default();
        f.put("Issuer", issuer.as_ref().map(dn).unwrap_or_default());
        f.put("This update", this.map(utc).unwrap_or_default());
        f.put("Next update", next.map(utc).unwrap_or_default());
        f.put(
            "Revoked",
            format!("{} certificates", scour_mesh::grouped(revoked)),
        );
        f.put("Signature", alg.as_ref().map(alg_name).unwrap_or_default());
        self.notes.push(("Certificate revocation list".into(), f));
    }

    fn draw(self) -> Flow {
        let mut b = Builder::default();
        let now = crate::facts::now();
        for (title, facts) in &self.notes {
            b.heading(3);
            b.words(title, false);
            b.end_heading();
            facts.draw(&mut b);
        }
        if self.certs.len() > 1 {
            b.heading(2);
            b.words(
                &format!("{} certificates", scour_mesh::grouped(self.certs.len())),
                false,
            );
            b.end_heading();
            let rows: Vec<Vec<String>> = self
                .certs
                .iter()
                .map(|c| {
                    vec![
                        c.title(),
                        short_name(&c.issuer),
                        c.not_after
                            .map(|t| utc(t)[..10].to_owned())
                            .unwrap_or_default(),
                        c.key.clone(),
                    ]
                })
                .collect();
            listed(
                &mut b,
                &["Subject", "Issued by", "Valid until", "Key"],
                vec![Align::Left; 4],
                &rows,
            );
        }
        for c in self.certs.iter().take(MOST_DRAWN) {
            c.draw(&mut b, now, self.certs.len() > 1);
        }
        if self.certs.len() > MOST_DRAWN {
            b.caption(&format!(
                "The other {} are in the list above only.",
                scour_mesh::grouped(self.certs.len() - MOST_DRAWN)
            ));
        }
        b.finish()
    }
}

/// A key's description, with the name a store gave it.
fn named(kind: String, friendly: Option<String>, sealed: bool) -> String {
    let open = if sealed { "" } else { ", not sealed" };
    match friendly {
        Some(n) => format!("“{n}”: {kind}{open}"),
        None => format!("{kind}{open}"),
    }
}

fn friendly_name(attrs: &Tlv) -> Option<String> {
    attrs.children().into_iter().find_map(|a| {
        let c = a.children();
        (c.first()?.oid()? == "1.2.840.113549.1.9.20")
            .then(|| c.get(1)?.children().first()?.text())
            .flatten()
    })
}

#[derive(Default)]
struct Cert {
    der: Vec<u8>,
    version: u64,
    serial: Vec<u8>,
    signature: String,
    issuer: Vec<(String, String)>,
    subject: Vec<(String, String)>,
    not_before: Option<i64>,
    not_after: Option<i64>,
    key: String,
    names: Vec<String>,
    ca: Option<(bool, Option<u64>)>,
    usage: Vec<&'static str>,
    extended: Vec<String>,
    ocsp: Vec<String>,
    issuers: Vec<String>,
    crls: Vec<String>,
    friendly: Option<String>,
}

impl Cert {
    fn read(der: &[u8]) -> Option<Cert> {
        let (outer, _) = der::read(der)?;
        if !outer.is(SEQUENCE) {
            return None;
        }
        let parts = outer.children();
        let (tbs, alg) = (parts.first()?, parts.get(1)?);
        if parts.len() != 3 || !tbs.is(SEQUENCE) || !parts[2].is(BIT_STRING) {
            return None;
        }
        let mut f = tbs.children().into_iter().peekable();
        let version = if f.peek()?.tag == 0xa0 {
            f.next()?.inner()?.number()? + 1
        } else {
            1
        };
        let serial = f.next().filter(|t| t.is(INTEGER))?;
        f.next().filter(|t| t.is(SEQUENCE))?;
        let issuer = f.next().filter(|t| t.is(SEQUENCE))?;
        let validity = f.next().filter(|t| t.is(SEQUENCE))?.children();
        let subject = f.next().filter(|t| t.is(SEQUENCE))?;
        let spki = f.next().filter(|t| t.is(SEQUENCE))?;
        let mut c = Cert {
            der: outer.whole.to_vec(),
            version,
            serial: serial
                .body
                .strip_prefix(&[0])
                .unwrap_or(serial.body)
                .to_vec(),
            signature: alg_name(alg),
            issuer: rdns(&issuer),
            subject: rdns(&subject),
            not_before: validity.first().and_then(Tlv::time),
            not_after: validity.get(1).and_then(Tlv::time),
            key: key_of(spki.whole).unwrap_or_default(),
            ..Cert::default()
        };
        for rest in f {
            if rest.tag == 0xa3
                && let Some(exts) = rest.inner()
            {
                c.extensions(&exts);
            }
        }
        Some(c)
    }

    fn extensions(&mut self, exts: &Tlv) {
        for e in exts.children() {
            let ec = e.children();
            let Some(id) = ec.first().and_then(Tlv::oid) else {
                continue;
            };
            let Some(value) = ec.last().and_then(Tlv::octets) else {
                continue;
            };
            let Some((v, _)) = der::read(&value) else {
                continue;
            };
            match id.as_str() {
                "2.5.29.17" => self.names = general_names(&v),
                "2.5.29.19" => {
                    let c = v.children();
                    let ca = c.first().is_some_and(|t| t.tag == 0x01 && t.body == [0xff]);
                    let path = c.iter().find(|t| t.is(INTEGER)).and_then(Tlv::number);
                    self.ca = Some((ca, path));
                }
                "2.5.29.15" if v.is(BIT_STRING) => {
                    const USES: [&str; 9] = [
                        "digital signature",
                        "non-repudiation",
                        "key encipherment",
                        "data encipherment",
                        "key agreement",
                        "certificate signing",
                        "CRL signing",
                        "encipher only",
                        "decipher only",
                    ];
                    let bits = v.body.get(1..).unwrap_or_default();
                    for (i, u) in USES.iter().enumerate() {
                        if bits.get(i / 8).is_some_and(|b| b & (0x80 >> (i % 8)) != 0) {
                            self.usage.push(u);
                        }
                    }
                }
                "2.5.29.37" => {
                    self.extended = v
                        .children()
                        .iter()
                        .filter_map(Tlv::oid)
                        .map(|o| name_of(&o))
                        .collect();
                }
                "1.3.6.1.5.5.7.1.1" => {
                    for ad in v.children() {
                        let c = ad.children();
                        let url = c
                            .get(1)
                            .filter(|t| t.tag == 0x86)
                            .map(|t| String::from_utf8_lossy(t.body).into_owned());
                        match (c.first().and_then(Tlv::oid).as_deref(), url) {
                            (Some("1.3.6.1.5.5.7.48.1"), Some(u)) => self.ocsp.push(u),
                            (Some("1.3.6.1.5.5.7.48.2"), Some(u)) => self.issuers.push(u),
                            _ => {}
                        }
                    }
                }
                "2.5.29.31" => {
                    fn uris(t: &Tlv, out: &mut Vec<String>, depth: usize) {
                        if depth > 6 {
                            return;
                        }
                        if t.tag == 0x86 {
                            out.push(String::from_utf8_lossy(t.body).into_owned());
                        } else if t.tag & 0x20 != 0 {
                            for c in t.children() {
                                uris(&c, out, depth + 1);
                            }
                        }
                    }
                    uris(&v, &mut self.crls, 0);
                }
                _ => {}
            }
        }
    }

    fn title(&self) -> String {
        short_name(&self.subject)
    }

    fn self_signed(&self) -> bool {
        self.subject == self.issuer
    }

    fn draw(&self, b: &mut Builder, now: i64, many: bool) {
        b.heading(if many { 3 } else { 2 });
        b.words(&self.title(), false);
        b.end_heading();
        let state = self.state(now);
        let by = if self.self_signed() {
            "signed by itself".to_owned()
        } else {
            format!("issued by {}", short_name(&self.issuer))
        };
        b.caption(&format!("Certificate · {by} · {state}"));
        let mut f = Facts::default();
        if let Some(n) = &self.friendly {
            f.put("Name in the store", n.clone());
        }
        f.put("Subject", join_dn(&self.subject));
        f.put("Issuer", join_dn(&self.issuer));
        f.put("Valid from", self.not_before.map(utc).unwrap_or_default());
        f.put("Valid until", self.not_after.map(utc).unwrap_or_default());
        f.put("Status", state);
        f.put("Names", self.names.join("\n"));
        f.put(
            "Kind",
            match self.ca {
                Some((true, Some(n))) => format!("a certificate authority, {n} below it at most"),
                Some((true, None)) => "a certificate authority".to_owned(),
                _ => "an end entity".to_owned(),
            },
        );
        f.put("Key", self.key.clone());
        f.put("Key usage", self.usage.join(", "));
        f.put("Extended key usage", self.extended.join(", "));
        f.put("Signature", self.signature.clone());
        f.put("Serial number", hex(&self.serial, ":"));
        f.put("Version", self.version.to_string());
        f.put("OCSP", self.ocsp.join("\n"));
        f.put("Issuer's certificate", self.issuers.join("\n"));
        f.put("Revocation list", self.crls.join("\n"));
        f.put("SHA-256", hex(&crate::digest::sha256(&self.der), ":"));
        f.put("SHA-1", hex(&crate::digest::sha1(&self.der), ":"));
        f.draw(b);
    }

    /// Whether it holds today, and for how long.
    fn state(&self, now: i64) -> String {
        let days = |s: i64| s.abs() / 86_400;
        match (self.not_before, self.not_after) {
            (Some(from), _) if now < from => {
                format!("not valid until {}", &utc(from)[..10])
            }
            (_, Some(until)) if now > until => {
                format!(
                    "expired {}, {} days ago",
                    &utc(until)[..10],
                    days(now - until)
                )
            }
            (_, Some(until)) => format!("valid, {} days left", days(until - now)),
            _ => "validity not read".into(),
        }
    }
}

/// A distinguished name's parts, in order, by their short names.
fn rdns(name: &Tlv) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for set in name.children() {
        for atv in set.children() {
            let c = atv.children();
            if let (Some(id), Some(v)) = (c.first().and_then(Tlv::oid), c.get(1)) {
                let value = v.text().unwrap_or_else(|| hex(v.body, ""));
                out.push((attribute(&id), value));
            }
        }
    }
    out
}

fn dn(name: &Tlv) -> String {
    join_dn(&rdns(name))
}

fn join_dn(parts: &[(String, String)]) -> String {
    parts
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What a person calls a certificate: its common name, its organisation's.
fn short_name(parts: &[(String, String)]) -> String {
    ["CN", "O", "OU", "E"]
        .iter()
        .find_map(|k| parts.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()))
        .or_else(|| parts.first().map(|(_, v)| v.clone()))
        .unwrap_or_else(|| "(no name)".into())
}

fn general_names(v: &Tlv) -> Vec<String> {
    v.children()
        .iter()
        .filter_map(|n| {
            let text = || String::from_utf8_lossy(n.body).into_owned();
            Some(match n.tag {
                0x82 => text(),
                0x81 => format!("e-mail {}", text()),
                0x86 => format!("URI {}", text()),
                0x87 => match n.body.len() {
                    4 => format!(
                        "IP {}",
                        n.body
                            .iter()
                            .map(u8::to_string)
                            .collect::<Vec<_>>()
                            .join(".")
                    ),
                    16 => format!(
                        "IP {}",
                        std::net::Ipv6Addr::from(<[u8; 16]>::try_from(n.body).ok()?)
                    ),
                    _ => return None,
                },
                0xa4 => format!(
                    "directory {}",
                    n.inner().map(|x| dn(&x)).unwrap_or_default()
                ),
                _ => return None,
            })
        })
        .collect()
}

/// A public key's kind and size, from its SubjectPublicKeyInfo.
fn key_of(spki: &[u8]) -> Option<String> {
    let (s, _) = der::read(spki)?;
    let c = s.children();
    let alg = c.first()?.children();
    let id = alg.first()?.oid()?;
    let key = c.get(1)?;
    Some(match id.as_str() {
        "1.2.840.113549.1.1.1" | "1.2.840.113549.1.1.10" => {
            let inside = key.body.get(1..)?;
            let (rsa, _) = der::read(inside)?;
            let bits = rsa.children().first()?.bits();
            format!("RSA, {bits} bits")
        }
        "1.2.840.10045.2.1" => {
            let curve = alg.get(1).and_then(Tlv::oid).map(|o| name_of(&o));
            format!(
                "EC, {}",
                curve.unwrap_or_else(|| "its curve given in full".into())
            )
        }
        other => name_of(other),
    })
}

/// A public key's shape, whole: its algorithm, then its key's bits, nothing
/// after.
fn is_public_key(der: &[u8]) -> bool {
    der::read(der).is_some_and(|(s, rest)| {
        let c = s.children();
        rest.is_empty() && c.len() == 2 && c[0].is(SEQUENCE) && c[1].is(BIT_STRING)
    })
}

/// A PKCS#8 key's algorithm, described.
fn pkcs8_alg(der: &[u8]) -> Option<String> {
    let (s, _) = der::read(der)?;
    let c = s.children();
    if !c.first()?.is(INTEGER) {
        return None;
    }
    let alg = c.get(1)?.children();
    let id = alg.first()?.oid()?;
    let inner = c.get(2)?.octets()?;
    Some(match id.as_str() {
        "1.2.840.113549.1.1.1" => {
            let (rsa, _) = der::read(&inner)?;
            format!("RSA, {} bits", rsa.children().get(1)?.bits())
        }
        "1.2.840.10045.2.1" => format!(
            "EC, {}",
            alg.get(1)
                .and_then(Tlv::oid)
                .map(|o| name_of(&o))
                .unwrap_or_default()
        ),
        other => name_of(other),
    })
}

/// An algorithm identifier, named; a password-based one with its cipher and
/// its rounds.
fn alg_name(alg: &Tlv) -> String {
    let c = alg.children();
    let Some(id) = c.first().and_then(Tlv::oid) else {
        return String::new();
    };
    if id == "1.2.840.113549.1.5.13" {
        // PBES2: a key derived, then a cipher.
        let params = c.get(1).map(Tlv::children).unwrap_or_default();
        let kdf = params.first().map(Tlv::children).unwrap_or_default();
        let rounds = kdf
            .get(1)
            .and_then(|p| p.children().get(1).and_then(Tlv::number));
        let cipher = params.get(1).map(alg_name).unwrap_or_default();
        return match rounds {
            Some(n) => format!(
                "{cipher}, PBKDF2 {} iterations",
                scour_mesh::grouped(n as usize)
            ),
            None => cipher,
        };
    }
    name_of(&id)
}

fn sealed_with(ci: &Tlv) -> Option<String> {
    let enc = ci.children().get(1)?.inner()?;
    let info = enc.children().get(1)?.children();
    Some(alg_name(info.get(1)?))
}

fn attribute(oid: &str) -> String {
    match oid {
        "2.5.4.3" => "CN",
        "2.5.4.4" => "SN",
        "2.5.4.5" => "serialNumber",
        "2.5.4.6" => "C",
        "2.5.4.7" => "L",
        "2.5.4.8" => "ST",
        "2.5.4.9" => "street",
        "2.5.4.10" => "O",
        "2.5.4.11" => "OU",
        "2.5.4.12" => "title",
        "2.5.4.15" => "businessCategory",
        "2.5.4.17" => "postalCode",
        "2.5.4.42" => "GN",
        "2.5.4.97" => "organizationIdentifier",
        "1.2.840.113549.1.9.1" => "E",
        "0.9.2342.19200300.100.1.25" => "DC",
        "0.9.2342.19200300.100.1.1" => "UID",
        "1.3.6.1.4.1.311.60.2.1.3" => "jurisdictionC",
        _ => return oid.to_owned(),
    }
    .to_owned()
}

/// An algorithm, a curve or a use, by the name people know it by.
fn name_of(oid: &str) -> String {
    match oid {
        "1.2.840.113549.1.1.1" => "RSA",
        "1.2.840.113549.1.1.4" => "MD5 with RSA",
        "1.2.840.113549.1.1.5" => "SHA-1 with RSA",
        "1.2.840.113549.1.1.10" => "RSASSA-PSS",
        "1.2.840.113549.1.1.11" => "SHA-256 with RSA",
        "1.2.840.113549.1.1.12" => "SHA-384 with RSA",
        "1.2.840.113549.1.1.13" => "SHA-512 with RSA",
        "1.2.840.113549.1.1.14" => "SHA-224 with RSA",
        "1.2.840.10045.4.1" => "ECDSA with SHA-1",
        "1.2.840.10045.4.3.2" => "ECDSA with SHA-256",
        "1.2.840.10045.4.3.3" => "ECDSA with SHA-384",
        "1.2.840.10045.4.3.4" => "ECDSA with SHA-512",
        "1.2.840.10045.3.1.7" => "P-256",
        "1.3.132.0.34" => "P-384",
        "1.3.132.0.35" => "P-521",
        "1.3.132.0.10" => "secp256k1",
        "1.3.36.3.3.2.8.1.1.7" => "brainpoolP256r1",
        "1.3.101.110" => "X25519",
        "1.3.101.111" => "X448",
        "1.3.101.112" => "Ed25519",
        "1.3.101.113" => "Ed448",
        "1.2.840.10040.4.1" => "DSA",
        "1.2.840.10040.4.3" => "DSA with SHA-1",
        "2.16.840.1.101.3.4.3.2" => "DSA with SHA-256",
        "1.3.14.3.2.26" => "SHA-1",
        "2.16.840.1.101.3.4.2.1" => "SHA-256",
        "2.16.840.1.101.3.4.2.2" => "SHA-384",
        "2.16.840.1.101.3.4.2.3" => "SHA-512",
        "1.2.840.113549.2.5" => "MD5",
        "1.2.840.113549.2.7" => "HMAC-SHA-1",
        "1.2.840.113549.2.9" => "HMAC-SHA-256",
        "2.16.840.1.101.3.4.1.2" => "AES-128-CBC",
        "2.16.840.1.101.3.4.1.22" => "AES-192-CBC",
        "2.16.840.1.101.3.4.1.42" => "AES-256-CBC",
        "1.2.840.113549.3.7" => "3DES-CBC",
        "1.2.840.113549.1.12.1.3" => "3DES (SHA-1)",
        "1.2.840.113549.1.12.1.6" => "RC2-40 (SHA-1)",
        "1.2.840.113549.1.12.1.5" => "RC2-128 (SHA-1)",
        "1.3.6.1.5.5.7.3.1" => "server authentication",
        "1.3.6.1.5.5.7.3.2" => "client authentication",
        "1.3.6.1.5.5.7.3.3" => "code signing",
        "1.3.6.1.5.5.7.3.4" => "e-mail protection",
        "1.3.6.1.5.5.7.3.8" => "time stamping",
        "1.3.6.1.5.5.7.3.9" => "OCSP signing",
        "2.5.29.37.0" => "any",
        "1.3.6.1.4.1.311.10.3.3" => "Microsoft server gated crypto",
        "1.3.6.1.4.1.311.20.2.2" => "smart card logon",
        _ => return oid.to_owned(),
    }
    .to_owned()
}

/// Content info's inner value, when it is of `kind`.
fn is_content(der: &[u8], kind: &str) -> bool {
    der::read(der)
        .and_then(|(s, _)| s.children().first().and_then(Tlv::oid))
        .is_some_and(|o| o == kind)
}

/// A signed-data content's own sequence.
fn content(der: &[u8]) -> Option<Tlv<'_>> {
    let (s, _) = der::read(der)?;
    s.children().get(1)?.inner()
}

/// A data content's bytes: its octet string, joined if BER split it.
fn data_of(der: &[u8]) -> Option<Vec<u8>> {
    let (s, _) = der::read(der)?;
    let c = s.children();
    if c.first()?.oid()? != "1.2.840.113549.1.7.1" {
        return None;
    }
    c.get(1)?.inner()?.octets()
}

fn is_pfx(der: &[u8]) -> bool {
    der::read(der).is_some_and(|(s, _)| {
        let c = s.children();
        c.first().and_then(Tlv::number) == Some(3)
            && c.get(1)
                .and_then(|ci| ci.children().first().and_then(Tlv::oid))
                .is_some_and(|o| o.starts_with("1.2.840.113549.1.7."))
    })
}

fn request_info(der: &[u8]) -> Option<Tlv<'_>> {
    let (s, _) = der::read(der)?;
    let info = s.children().into_iter().next()?;
    let c = info.children();
    (c.first()?.number()? == 0
        && c.get(1)?.is(SEQUENCE)
        && c.get(2)?.is(SEQUENCE)
        && c.get(3)?.tag == 0xa0)
        .then_some(info)
}

fn crl_info(der: &[u8]) -> Option<Tlv<'_>> {
    let (s, _) = der::read(der)?;
    let info = s.children().into_iter().next()?;
    let c = info.children();
    let skip = usize::from(c.first()?.is(INTEGER));
    (c.get(skip)?.is(SEQUENCE)
        && c.get(skip + 1)?.is(SEQUENCE)
        && matches!(c.get(skip + 2)?.tag, 0x17 | 0x18))
    .then_some(info)
}

/// The PEM blocks of a text: each one's label, its headers, its bytes.
#[allow(clippy::type_complexity)]
fn pem(bytes: &[u8]) -> Option<Vec<(String, Vec<String>, Vec<u8>)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    if !text.contains("-----BEGIN ") {
        return None;
    }
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("-----BEGIN ") {
        let after = &rest[at + 11..];
        let Some(close) = after.find("-----") else {
            break;
        };
        let label = after[..close].trim().to_owned();
        let body_start = &after[close + 5..];
        let end_mark = format!("-----END {label}-----");
        let Some(end) = body_start.find(&end_mark) else {
            break;
        };
        let body = &body_start[..end];
        let mut headers = Vec::new();
        let mut b64 = String::new();
        for line in body.lines() {
            let line = line.trim();
            if line.contains(':') {
                headers.push(line.to_owned());
            } else {
                b64.push_str(line);
            }
        }
        if let Some(der) = scour_flow::decode(&b64) {
            out.push((label, headers, der));
        }
        rest = &body_start[end + end_mark.len()..];
    }
    (!out.is_empty()).then_some(out)
}

/// `RSA PRIVATE KEY` as a heading: `RSA private key`.
fn sentence(label: &str) -> String {
    let lower = label.to_lowercase();
    let mut c = lower.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// OpenSSH's wire strings and numbers.
struct Ssh<'a>(&'a [u8]);

impl<'a> Ssh<'a> {
    fn u32(&mut self) -> Option<u32> {
        let (n, rest) = self.0.split_at_checked(4)?;
        self.0 = rest;
        Some(u32::from_be_bytes(n.try_into().ok()?))
    }
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        let (b, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(b)
    }
    fn text(&mut self) -> Option<String> {
        self.bytes()
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }
}

/// As `ssh-keygen -l` writes it: `SHA256:` and unpadded base64.
fn ssh_fingerprint(public: &[u8]) -> String {
    let b64 = scour_flow::encode(&crate::digest::sha256(public));
    format!("SHA256:{}", b64.trim_end_matches('='))
}

#[cfg(test)]
mod tests;
