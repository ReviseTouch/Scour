//! A compiled Java class (`.class`): the class as its source declared it —
//! its name, what it extends, its fields and its methods — and the Java it
//! needs.

use scour_flow::Flow;

use super::title;
use crate::build::Builder;
use crate::ends::{Ends, Order::Big};
use crate::facts::{Facts, said};

const MOST_MEMBERS: usize = 400;

enum Constant {
    Text(String),
    /// A class, by the constant that names it.
    Class(u16),
    Other,
}

struct Class<'a> {
    b: Ends<'a>,
    at: u64,
    pool: Vec<Constant>,
}

pub(super) fn flow(b: &Ends) -> Result<Flow, String> {
    read(b).ok_or_else(|| "cut short".into())
}

fn read(b: &Ends) -> Option<Flow> {
    let mut c = Class {
        b: *b,
        at: 8,
        pool: vec![Constant::Other],
    };
    let major = b.u16(6, Big)?;
    let count = c.u16()?;
    while c.pool.len() < usize::from(count) {
        c.constant()?;
    }
    let flags = c.u16()?;
    let name = c.class()?;
    let parent = c.class().unwrap_or_default();
    let above: Vec<String> = (0..c.u16()?).map_while(|_| c.class()).collect();
    let fields = c.members(false)?;
    let methods = c.members(true)?;
    let mut source = String::new();
    for _ in 0..c.u16()? {
        let (what, size) = (c.u16()?, c.u32()?);
        if c.text(what) == "SourceFile" {
            source = c.b.u16(c.at, Big).map(|n| c.text(n)).unwrap_or_default();
        }
        c.at += u64::from(size);
    }

    let mut out = Builder::default();
    let short = name.rsplit('.').next().unwrap_or(&name).to_owned();
    title(&mut out, &short, &said("Compiled Java class"));
    let mut f = Facts::default();
    f.put(
        "Package",
        name.rsplit_once('.').map_or("", |(p, _)| p).to_owned(),
    );
    f.put("Needs", java(major));
    f.put("Source file", source);
    f.draw(&mut out);

    let interface = flags & 0x0200 != 0;
    let kind = match flags {
        x if x & 0x2000 != 0 => "@interface",
        x if x & 0x4000 != 0 => "enum",
        _ if interface => "interface",
        _ => "class",
    };
    let mut code = format!("{}{kind} {short}", modifiers(flags & !0x0620, false));
    if !interface && !matches!(parent.as_str(), "" | "java.lang.Object" | "java.lang.Enum") {
        code.push_str(&format!(" extends {}", plain(&parent)));
    }
    if !above.is_empty() {
        let all: Vec<String> = above.iter().map(|n| plain(n)).collect();
        let word = if interface { "extends" } else { "implements" };
        code.push_str(&format!(" {word} {}", all.join(", ")));
    }
    code.push_str(" {\n");
    for f in &fields {
        code.push_str(&format!("    {f};\n"));
    }
    if !fields.is_empty() && !methods.is_empty() {
        code.push('\n');
    }
    for m in &methods {
        code.push_str(&format!("    {};\n", m.replace("<init>", &short)));
    }
    code.push('}');
    out.code_block(&code);
    Some(out.finish())
}

/// The Java a class's version asks for.
fn java(major: u16) -> String {
    match major {
        45..=48 => format!("Java 1.{}", major - 44),
        n => format!("Java {}", n.saturating_sub(44)),
    }
}

impl Class<'_> {
    fn u16(&mut self) -> Option<u16> {
        self.at += 2;
        self.b.u16(self.at - 2, Big)
    }

    fn u32(&mut self) -> Option<u32> {
        self.at += 4;
        self.b.u32(self.at - 4, Big)
    }

    fn constant(&mut self) -> Option<()> {
        let tag = self.b.u8(self.at)?;
        self.at += 1;
        let one = match tag {
            1 => {
                let n = usize::from(self.u16()?);
                let text = self.b.get(self.at, n)?;
                self.at += n as u64;
                Constant::Text(String::from_utf8_lossy(text).into_owned())
            }
            7 => Constant::Class(self.u16()?),
            8 | 16 | 19 | 20 => {
                self.at += 2;
                Constant::Other
            }
            15 => {
                self.at += 3;
                Constant::Other
            }
            3 | 4 | 9..=12 | 17 | 18 => {
                self.at += 4;
                Constant::Other
            }
            // A long and a double take two places in the table.
            5 | 6 => {
                self.at += 8;
                self.pool.push(Constant::Other);
                Constant::Other
            }
            _ => return None,
        };
        self.pool.push(one);
        Some(())
    }

    fn text(&self, at: u16) -> String {
        match self.pool.get(usize::from(at)) {
            Some(Constant::Text(t)) => t.clone(),
            _ => String::new(),
        }
    }

    fn class(&mut self) -> Option<String> {
        match self.u16().map(usize::from).and_then(|n| self.pool.get(n))? {
            Constant::Class(n) => Some(self.text(*n).replace('/', ".")),
            _ => None,
        }
    }

    /// Fields or methods as the source declares them; what the compiler
    /// added for itself is left out.
    fn members(&mut self, methods: bool) -> Option<Vec<String>> {
        let mut out = Vec::new();
        for _ in 0..self.u16()? {
            let flags = self.u16()?;
            let (name, kind) = (self.u16()?, self.u16()?);
            for _ in 0..self.u16()? {
                self.u16()?;
                self.at += u64::from(self.u32()?);
            }
            let (name, kind) = (self.text(name), self.text(kind));
            if flags & 0x1000 != 0 || name == "<clinit>" || out.len() >= MOST_MEMBERS {
                continue;
            }
            let look = modifiers(flags, methods);
            out.push(if methods {
                let (takes, gives) = signature(&kind);
                let gives = if name == "<init>" {
                    String::new()
                } else {
                    format!("{gives} ")
                };
                format!("{look}{gives}{name}({})", takes.join(", "))
            } else {
                format!("{look}{} {name}", type_of(&mut kind.as_str()))
            });
        }
        Some(out)
    }
}

fn modifiers(flags: u16, method: bool) -> String {
    let mut out = String::new();
    for (bit, word) in [
        (0x0001, "public "),
        (0x0002, "private "),
        (0x0004, "protected "),
        (0x0400, "abstract "),
        (0x0008, "static "),
        (0x0010, "final "),
        (0x0020, "synchronized "),
        (0x0100, "native "),
    ] {
        if flags & bit != 0 && (method || !matches!(bit, 0x0020 | 0x0100)) {
            out.push_str(word);
        }
    }
    out
}

/// `(ILjava/lang/String;)V` as what it takes and what it gives.
fn signature(kind: &str) -> (Vec<String>, String) {
    let mut rest = kind.strip_prefix('(').unwrap_or(kind);
    let mut takes = Vec::new();
    while !rest.is_empty() && !rest.starts_with(')') {
        takes.push(type_of(&mut rest));
    }
    rest = rest.strip_prefix(')').unwrap_or(rest);
    (takes, type_of(&mut rest))
}

/// The type `rest` starts with, taken off it.
fn type_of(rest: &mut &str) -> String {
    let arrays = rest.bytes().take_while(|&c| c == b'[').count();
    *rest = &rest[arrays..];
    let first = rest.chars().next();
    let name = match first {
        Some('L') => {
            let end = rest.find(';').unwrap_or(rest.len());
            let name = plain(&rest[1..end].replace('/', "."));
            *rest = rest.get(end + 1..).unwrap_or("");
            name
        }
        Some(c) => {
            *rest = &rest[c.len_utf8()..];
            match c {
                'B' => "byte",
                'C' => "char",
                'D' => "double",
                'F' => "float",
                'I' => "int",
                'J' => "long",
                'S' => "short",
                'Z' => "boolean",
                'V' => "void",
                _ => "?",
            }
            .to_owned()
        }
        None => "?".into(),
    };
    name + &"[]".repeat(arrays)
}

/// A class by its own name, its package left off.
fn plain(name: &str) -> String {
    name.rsplit('.').next().unwrap_or(name).replace('$', ".")
}
