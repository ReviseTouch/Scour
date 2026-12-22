use super::*;

/// `openssl req -utf8 -x509` with a P-256 key: three names, server use.
const EC: &str = "-----BEGIN CERTIFICATE-----
MIIB6zCCAZGgAwIBAgIUFz4SlDE+I6Q78PdBwuIJeSkB1PIwCgYIKoZIzj0EAwIw
NzELMAkGA1UEBhMCVFIxEzARBgNVBAoMCsOWcm5layBMdGQxEzARBgNVBAMMCm9y
bmVrLnRlc3QwHhcNMjYxMjA2MTYzODI0WhcNMzYxMjAzMTYzODI0WjA3MQswCQYD
VQQGEwJUUjETMBEGA1UECgwKw5ZybmVrIEx0ZDETMBEGA1UEAwwKb3JuZWsudGVz
dDBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABFHn8D4zQb3d1SGyo5TohIKh4hYa
dQ4P7ePuQOJ470gf5x1zoR9oyHBPbfR3w3qxRqa2ZM8Lm5fAi50LaMxXZBajezB5
MB0GA1UdDgQWBBThRZ7+9tcCZJWSWid4UJlL9ViHmTArBgNVHREEJDAiggpvcm5l
ay50ZXN0gg53d3cub3JuZWsudGVzdIcECgAAATATBgNVHSUEDDAKBggrBgEFBQcD
ATAJBgNVHRMEAjAAMAsGA1UdDwQEAwIHgDAKBggqhkjOPQQDAgNIADBFAiAHAEC1
BNcaar//gBeKeogfSUbFp4rTQiHIo1Y9nHriKQIhALqHCUEz/dMXagZKM3q7Mze/
Fu6G2sV/p1Pk/yfra3TE
-----END CERTIFICATE-----
";

/// A root, RSA 2048, thirty days: a certificate authority.
const ROOT: &str = "-----BEGIN CERTIFICATE-----
MIIC/jCCAeagAwIBAgIUIFDrUUp0Em8m/Qclqv1ayY221n8wDQYJKoZIhvcNAQEL
BQAwFzEVMBMGA1UEAwwMVGVzdCBSb290IENBMB4XDTI2MTIwNjE2MzgxMloXDTI3
MDEwNTE2MzgxMlowFzEVMBMGA1UEAwwMVGVzdCBSb290IENBMIIBIjANBgkqhkiG
9w0BAQEFAAOCAQ8AMIIBCgKCAQEAwHY0dt5dtotX32I05mD+FDWSAyEIhVqRvseV
lML/WxA1DRhBMXBpNcvyJ5RHypyz6wlMs3L65ERGy5UGd4MYYjNlG0X3x4HTSyR3
9UHLihJ+Jdyd9Ze9N3J6WkV4vqgzOieS1mkv1HuX4zaJMiwEkaRrbr01e9GDwLfZ
5tqRrc1t+WR2juULGwC8cIGmS2ScRCV29gXcRJjD882xj+mvc+qUkpN4EgTb2xRA
eMzb95b754Qxw16O+PKWAeG6aCy1xQlBCshYJhvB219Nop7Od9onvAvU7TqggbzM
g+yRNSKcO2nKhHZVb1b/DZaY4w5PS3A1TgNB+/aIEbNvNNRuMQIDAQABo0IwQDAd
BgNVHQ4EFgQUxd1bcF4IS2ltKxLxpty7JcXdfzcwEgYDVR0TAQH/BAgwBgEB/wIB
ATALBgNVHQ8EBAMCAQYwDQYJKoZIhvcNAQELBQADggEBAHyTNwGFjleE99Dlil+O
Y8wJRM9omFHMueAMm2bFWxv7JZh6emd83sWOnANk4UWEd3lK11XNqDmJE10pCd1X
a2YBVJgaocnubvMY+Fl2ccpBNcGnTdxXL2WKhzcHg2f0rYKnuklph9RzbSuBG74e
kIhvbfr/xEu+/QwFWeU+51/f3OJFX24u0gGJcx0WwGRGgwH26KI5RFOA6W7s/vp6
sVQ1DgtbPQyKxS4EH0DCj/E8am5nALjrD2TWdAMFQPaH+8LvKhKe8hjMH+qYDNKk
c5d6E1XA+ZyEUtfF/RbsC7yL40g9xx+xDnG5il4mWT9qRLDJ2DSn1gFEcBrd3Y21
kP0=
-----END CERTIFICATE-----
";

/// `openssl crl2pkcs7 -nocrl` of the two.
const CHAIN: &str = "MIIFHAYJKoZIhvcNAQcCoIIFDTCCBQkCAQExADALBgkqhkiG9w0BBwGgggTxMIIB6zCCAZGgAwIBAgIUFz4SlDE+I6Q78PdB\
wuIJeSkB1PIwCgYIKoZIzj0EAwIwNzELMAkGA1UEBhMCVFIxEzARBgNVBAoMCsOWcm5layBMdGQxEzARBgNVBAMMCm9ybmVr\
LnRlc3QwHhcNMjYxMjA2MTYzODI0WhcNMzYxMjAzMTYzODI0WjA3MQswCQYDVQQGEwJUUjETMBEGA1UECgwKw5ZybmVrIEx0\
ZDETMBEGA1UEAwwKb3JuZWsudGVzdDBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABFHn8D4zQb3d1SGyo5TohIKh4hYadQ4P\
7ePuQOJ470gf5x1zoR9oyHBPbfR3w3qxRqa2ZM8Lm5fAi50LaMxXZBajezB5MB0GA1UdDgQWBBThRZ7+9tcCZJWSWid4UJlL\
9ViHmTArBgNVHREEJDAiggpvcm5lay50ZXN0gg53d3cub3JuZWsudGVzdIcECgAAATATBgNVHSUEDDAKBggrBgEFBQcDATAJ\
BgNVHRMEAjAAMAsGA1UdDwQEAwIHgDAKBggqhkjOPQQDAgNIADBFAiAHAEC1BNcaar//gBeKeogfSUbFp4rTQiHIo1Y9nHri\
KQIhALqHCUEz/dMXagZKM3q7Mze/Fu6G2sV/p1Pk/yfra3TEMIIC/jCCAeagAwIBAgIUIFDrUUp0Em8m/Qclqv1ayY221n8w\
DQYJKoZIhvcNAQELBQAwFzEVMBMGA1UEAwwMVGVzdCBSb290IENBMB4XDTI2MTIwNjE2MzgxMloXDTI3MDEwNTE2MzgxMlow\
FzEVMBMGA1UEAwwMVGVzdCBSb290IENBMIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAwHY0dt5dtotX32I05mD+\
FDWSAyEIhVqRvseVlML/WxA1DRhBMXBpNcvyJ5RHypyz6wlMs3L65ERGy5UGd4MYYjNlG0X3x4HTSyR39UHLihJ+Jdyd9Ze9\
N3J6WkV4vqgzOieS1mkv1HuX4zaJMiwEkaRrbr01e9GDwLfZ5tqRrc1t+WR2juULGwC8cIGmS2ScRCV29gXcRJjD882xj+mv\
c+qUkpN4EgTb2xRAeMzb95b754Qxw16O+PKWAeG6aCy1xQlBCshYJhvB219Nop7Od9onvAvU7TqggbzMg+yRNSKcO2nKhHZV\
b1b/DZaY4w5PS3A1TgNB+/aIEbNvNNRuMQIDAQABo0IwQDAdBgNVHQ4EFgQUxd1bcF4IS2ltKxLxpty7JcXdfzcwEgYDVR0T\
AQH/BAgwBgEB/wIBATALBgNVHQ8EBAMCAQYwDQYJKoZIhvcNAQELBQADggEBAHyTNwGFjleE99Dlil+OY8wJRM9omFHMueAM\
m2bFWxv7JZh6emd83sWOnANk4UWEd3lK11XNqDmJE10pCd1Xa2YBVJgaocnubvMY+Fl2ccpBNcGnTdxXL2WKhzcHg2f0rYKn\
uklph9RzbSuBG74ekIhvbfr/xEu+/QwFWeU+51/f3OJFX24u0gGJcx0WwGRGgwH26KI5RFOA6W7s/vp6sVQ1DgtbPQyKxS4E\
H0DCj/E8am5nALjrD2TWdAMFQPaH+8LvKhKe8hjMH+qYDNKkc5d6E1XA+ZyEUtfF/RbsC7yL40g9xx+xDnG5il4mWT9qRLDJ\
2DSn1gFEcBrd3Y21kP0xAA==";

fn text(flow: &Flow) -> String {
    flow.text()
}

#[test]
fn a_certificate_is_who_it_names_and_for_what() {
    let flow = flow(EC.as_bytes()).unwrap();
    let t = text(&flow);
    assert!(t.contains("ornek.test"), "{t}");
    assert!(t.contains("C=TR, O=Örnek Ltd, CN=ornek.test"), "{t}");
    assert!(t.contains("www.ornek.test"), "{t}");
    assert!(t.contains("IP 10.0.0.1"), "{t}");
    assert!(t.contains("EC, P-256"), "{t}");
    assert!(t.contains("ECDSA with SHA-256"), "{t}");
    assert!(t.contains("server authentication"), "{t}");
    assert!(t.contains("digital signature"), "{t}");
    assert!(t.contains("an end entity"), "{t}");
    assert!(t.contains("signed by itself"), "{t}");
    assert!(t.contains("2036-12-03 16:38:24 UTC"), "{t}");
    assert!(
        t.contains("17:3E:12:94:31:3E:23:A4:3B:F0:F7:41:C2:E2:09:79:29:01:D4:F2"),
        "{t}"
    );
    assert!(
        t.contains("51:A9:6C:CD:E8:83:C7:23:23:6B:D7:C1:71:E3:04:18:AA:66:31:6D:BD:9E:14:5B:B7:DC:77:ED:86:1F:16:C3"),
        "{t}"
    );
    // The same in DER.
    let der = scour_flow::decode(
        &EC.lines()
            .filter(|l| !l.starts_with("-----"))
            .collect::<String>(),
    )
    .unwrap();
    assert!(text(&super::flow(&der).unwrap()).contains("C=TR, O=Örnek Ltd, CN=ornek.test"));
}

#[test]
fn a_bundle_and_a_chain_are_listed_then_drawn() {
    let both = format!("{EC}{ROOT}");
    let t = text(&flow(both.as_bytes()).unwrap());
    assert!(t.contains("2 certificates"), "{t}");
    assert!(t.contains("Test Root CA"), "{t}");
    assert!(
        t.contains("a certificate authority, 1 below it at most"),
        "{t}"
    );
    assert!(t.contains("RSA, 2048 bits"), "{t}");
    let der = scour_flow::decode(&CHAIN.replace(['\\', '\n'], "")).unwrap();
    let t = text(&flow(&der).unwrap());
    assert!(t.contains("PKCS#7 signed data"), "{t}");
    assert!(t.contains("2 certificates"), "{t}");
}

#[test]
fn a_private_key_is_described_and_not_shown() {
    // An RSA key's structure with a 2048-bit modulus of zeros but its top bit.
    let mut modulus = vec![0u8; 257];
    modulus[1] = 0x80;
    let mut inner = vec![0x02, 0x01, 0x00, 0x02, 0x82, 0x01, 0x01];
    inner.extend(&modulus);
    inner.extend([0x02, 0x03, 0x01, 0x00, 0x01]);
    let mut key = vec![0x30, 0x82];
    key.extend((inner.len() as u16).to_be_bytes());
    key.extend(&inner);
    let label = ["RSA", "PRIVATE", "KEY"].join(" ");
    let pem = format!(
        "-----BEGIN {label}-----\n{}\n-----END {label}-----\n",
        scour_flow::encode(&key)
    );
    let t = text(&flow(pem.as_bytes()).unwrap());
    assert!(t.contains("RSA, 2048 bits"), "{t}");
    assert!(t.contains("anyone who has the file has the key"), "{t}");
    assert!(t.contains("never shown"), "{t}");
    assert!(!t.contains(&scour_flow::encode(&key)[..20]), "{t}");
}

#[test]
fn what_is_no_certificate_is_refused() {
    assert!(flow(b"hello").is_err());
    assert!(flow(&[0x30, 0x03, 0x02, 0x01, 0x05]).is_err());
}

#[test]
fn a_bare_public_key_is_named() {
    // `ornek.test`'s key, as `openssl pkey -pubin -outform DER` writes it.
    let der = scour_flow::decode(
        "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEUefwPjNBvd3VIbKjlOiEgqHiFhp1Dg/t4+5A4njvSB/nHXOhH2jIcE9t9HfDerFGprZkzwubl8CLnQtozFdkFg==",
    )
    .unwrap();
    let t = text(&flow(&der).unwrap());
    assert!(t.contains("Public key") && t.contains("EC, P-256"), "{t}");
    // The same shape with something after it is not one.
    let mut more = der.clone();
    more.extend([0x05, 0x00]);
    assert!(flow(&more).is_err());
}
