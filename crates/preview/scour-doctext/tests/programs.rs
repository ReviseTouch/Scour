//! What a preview says of a program, a library or a compiled part of one:
//! small ones kept beside this file (`programs/make.sh` makes them) and ones
//! built here, byte by byte.

const PROGRAM: &[u8] = include_bytes!("programs/program.elf");
const LIBRARY: &[u8] = include_bytes!("programs/library.so");
const DRIVER: &[u8] = include_bytes!("programs/driver.ko");
const DLL: &[u8] = include_bytes!("programs/library.dll");
const DYLIB: &[u8] = include_bytes!("programs/library.dylib");

/// The words of what is shown, a line each.
fn seen(bytes: &[u8]) -> String {
    scour_doctext::seen(bytes, bytes.len() as u64)
        .bounded()
        .text()
}

/// Every one of `lines` is in `text`, each after the one before it.
fn says(text: &str, lines: &[&str]) {
    let mut rest = text.lines();
    for line in lines {
        assert!(
            rest.any(|l| l == *line),
            "no {line:?} in its place in\n{text}"
        );
    }
}

#[test]
fn a_linux_program_says_what_it_needs() {
    let t = seen(PROGRAM);
    says(&t, &["Program", "Runs on", "64-bit Intel and AMD (x86-64)"]);
    says(&t, &["Started by", "/lib64/ld-linux-x86-64.so.2"]);
    says(&t, &["Looks for libraries in", "$ORIGIN/../lib"]);
    says(&t, &["Libraries it uses", "libsample.so.2"]);
    says(&t, &["Names it offers", "greet", "_start"]);
}

#[test]
fn a_linux_library_is_named_as_programs_ask_for_it() {
    let t = seen(LIBRARY);
    says(
        &t,
        &["libsample.so.2", "Shared library", "64-bit ARM (arm64)"],
    );
    says(&t, &["Names it offers", "add", "answer"]);
}

#[test]
fn a_kernel_module_says_what_its_maker_wrote_in_it() {
    let t = seen(DRIVER);
    says(
        &t,
        &[
            "sample",
            "Linux kernel module",
            "A sample driver",
            "1.4",
            "Somebody",
            "GPL",
        ],
    );
    says(
        &t,
        &[
            "For the kernel",
            "6.17.1 SMP preempt",
            "Needs modules",
            "usbcore",
            "mii",
        ],
    );
}

#[test]
fn a_windows_library_says_when_it_was_built_and_what_it_offers() {
    let t = seen(DLL);
    says(
        &t,
        &[
            "Windows library",
            "64-bit Intel and AMD (x86-64)",
            "2023-11-14 22:13:20 UTC",
            "not signed",
        ],
    );
    says(&t, &["Functions it offers", "add", "answer"]);
}

#[test]
fn a_mac_library_says_its_version_and_the_system_it_needs() {
    let t = seen(DYLIB);
    says(
        &t,
        &["libsample.2.dylib", "Shared library", "2.1", "macOS 10.15"],
    );
    says(&t, &["Libraries it uses", "/usr/lib/libSystem.B.dylib"]);
}

/// The program running this test, whatever system it runs on.
#[test]
fn a_program_of_this_system_is_known_as_one() {
    let bytes = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    let t = seen(&bytes);
    says(&t, &["Runs on"]);
    assert!(!t.contains("Its first bytes"), "{t}");
}

#[test]
fn a_program_with_only_its_ends_read_is_still_known() {
    let mut whole = PROGRAM.to_vec();
    whole.resize(1 << 20, 0);
    let ends: Vec<u8> = [&whole[..64 << 10], &whole[whole.len() - (64 << 10)..]].concat();
    let t = scour_doctext::seen(&ends, whole.len() as u64)
        .bounded()
        .text();
    says(
        &t,
        &[
            "Program",
            "Started by",
            "Libraries it uses",
            "libsample.so.2",
        ],
    );
}

/// A string as WebAssembly writes it.
fn wasm_name(s: &str) -> Vec<u8> {
    [&[s.len() as u8], s.as_bytes()].concat()
}

fn wasm_part(id: u8, body: &[u8]) -> Vec<u8> {
    [&[id, body.len() as u8], body].concat()
}

#[test]
fn a_webassembly_module_says_what_it_asks_for_and_offers() {
    let mut b = b"\0asm\x01\0\0\0".to_vec();
    b.extend(wasm_part(1, &[1, 0x60, 0, 0]));
    let import = [&[1][..], &wasm_name("env"), &wasm_name("log"), &[0, 0]].concat();
    b.extend(wasm_part(2, &import));
    b.extend(wasm_part(3, &[1, 0]));
    let export = [&[1][..], &wasm_name("run"), &[0, 1]].concat();
    b.extend(wasm_part(7, &export));
    let by = [
        &wasm_name("producers")[..],
        &[1],
        &wasm_name("language"),
        &[1],
        &wasm_name("Rust"),
        &wasm_name("2021"),
    ]
    .concat();
    b.extend(wasm_part(0, &by));
    let t = seen(&b);
    says(&t, &["WebAssembly module", "Written in", "Rust 2021"]);
    says(&t, &["What it offers", "run"]);
    says(&t, &["What it asks for", "env", "log"]);
}

#[test]
fn a_java_class_is_its_declaration() {
    let mut b = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 61];
    // The names, each a constant, and the two classes named by them.
    let names = [
        "com/x/Lamp",
        "java/lang/Object",
        "on",
        "Z",
        "set",
        "(ILjava/lang/String;)V",
        "SourceFile",
        "Lamp.java",
    ];
    b.extend((names.len() as u16 + 3).to_be_bytes());
    for n in names {
        b.push(1);
        b.extend((n.len() as u16).to_be_bytes());
        b.extend(n.as_bytes());
    }
    b.extend([7, 0, 1, 7, 0, 2]);
    // Public, itself, its parent, no interface.
    b.extend([0, 0x21, 0, 9, 0, 10, 0, 0]);
    // private boolean on; public void set(int, String);
    b.extend([0, 1, 0, 2, 0, 3, 0, 4, 0, 0]);
    b.extend([0, 1, 0, 1, 0, 5, 0, 6, 0, 0]);
    b.extend([0, 1, 0, 7, 0, 0, 0, 2, 0, 8]);
    let t = seen(&b);
    says(
        &t,
        &[
            "Lamp",
            "Compiled Java class",
            "Package",
            "com.x",
            "Java 17",
            "Lamp.java",
        ],
    );
    says(
        &t,
        &[
            "public class Lamp {",
            "    private boolean on;",
            "    public void set(int, String);",
            "}",
        ],
    );
}

#[test]
fn a_static_library_lists_its_parts() {
    let part = |name: &str, body: &str| {
        let pad = if body.len() % 2 == 1 { "\n" } else { "" };
        format!(
            "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n{body}{pad}",
            0,
            0,
            0,
            644,
            body.len()
        )
    };
    let b = [
        "!<arch>\n".to_owned(),
        part("/", "index"),
        part("//", "a_part_with_a_long_name.o/\n"),
        part("short.o/", "abc"),
        part("/0", "abcd"),
        part("#1/8", "bsd.o\0\0\0xyz"),
    ]
    .concat();
    let t = seen(b.as_bytes());
    says(
        &t,
        &[
            "Parts",
            "3",
            "short.o",
            "3 B",
            "a_part_with_a_long_name.o",
            "4 B",
            "bsd.o",
            "3 B",
        ],
    );
}

#[test]
fn compiled_python_says_which_python_and_shows_its_text() {
    let mut b = 3571u16.to_le_bytes().to_vec();
    b.extend(b"\r\n\0\0\0\0");
    b.extend(1_700_000_000u32.to_le_bytes());
    b.extend(120u32.to_le_bytes());
    b.extend(b"\xe3\0\0\0\0Adds what is asked for\0\0\0\0");
    let t = seen(&b);
    says(
        &t,
        &[
            "Compiled Python code",
            "Made by",
            "Python 3.13",
            "2023-11-14 22:13:20 UTC",
            "120 B",
        ],
    );
    says(&t, &["Text in it", "Adds what is asked for"]);
}

#[test]
fn an_android_apps_code_is_counted_by_package() {
    let names = ["Lcom/x/A;", "Lcom/x/B;", "Lorg/y/C;"];
    let mut b = b"dex\n035\0".to_vec();
    b.resize(0x70, 0);
    let put = |b: &mut Vec<u8>, at: usize, n: u32| {
        b[at..at + 4].copy_from_slice(&n.to_le_bytes());
    };
    // Where each table starts: strings, types, classes, then the strings.
    let (strings, types, classes) = (0x70, 0x70 + 12, 0x70 + 24);
    let text = classes + 96;
    for (at, n) in [
        (0x38, 3),
        (0x3c, strings),
        (0x40, 3),
        (0x44, types),
        (0x60, 3),
        (0x64, classes),
    ] {
        put(&mut b, at, n);
    }
    b.resize(text as usize, 0);
    for (n, name) in names.iter().enumerate() {
        let n = n as u32;
        let at = b.len() as u32;
        put(&mut b, (strings + n * 4) as usize, at);
        put(&mut b, (types + n * 4) as usize, n);
        put(&mut b, (classes + n * 32) as usize, n);
        b.push(name.len() as u8);
        b.extend(name.as_bytes());
        b.push(0);
    }
    let t = seen(&b);
    says(
        &t,
        &[
            "Code of an Android app",
            "Classes",
            "3",
            "Packages in it",
            "com.x",
            "2",
            "org.y",
            "1",
        ],
    );
}

/// Cut short anywhere, or with any byte wrong, there is still something to
/// show and never a crash.
#[test]
fn a_damaged_program_is_shown_all_the_same() {
    for whole in [PROGRAM, LIBRARY, DRIVER, DLL, DYLIB] {
        for cut in (0..whole.len()).step_by(37) {
            seen(&whole[..cut]);
        }
        let mut b = whole.to_vec();
        for at in (0..b.len().min(2048)).step_by(3) {
            for wrong in [0xff, 0x7f, 0] {
                let was = std::mem::replace(&mut b[at], wrong);
                assert!(!seen(&b).is_empty());
                b[at] = was;
            }
        }
    }
}
