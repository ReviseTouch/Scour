//! Public types for file format metadata and magic-byte verification.

use serde::{Deserialize, Serialize};

/// Underlying container or framing family of a file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Container {
    #[default]
    None = 0,
    Zip = 1,
    Xml = 2,
    Text = 3,
    Gzip = 4,
    Sqlite = 5,
    Elf = 6,
    Pe = 7,
    Riff = 8,
    IsoBmff = 9,
    Ole2 = 10,
    Tar = 11,
    Pdf = 12,
}

impl Container {
    pub(crate) fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Zip,
            2 => Self::Xml,
            3 => Self::Text,
            4 => Self::Gzip,
            5 => Self::Sqlite,
            6 => Self::Elf,
            7 => Self::Pe,
            8 => Self::Riff,
            9 => Self::IsoBmff,
            10 => Self::Ole2,
            11 => Self::Tar,
            12 => Self::Pdf,
            _ => Self::None,
        }
    }

    /// Localized human-readable container name.
    pub fn label(self, turkish: bool) -> &'static str {
        match (self, turkish) {
            (Self::None, _) => "",
            (Self::Zip, true) => "ZIP kapsayıcısı",
            (Self::Zip, false) => "ZIP container",
            (Self::Xml, true) => "XML belgesi",
            (Self::Xml, false) => "XML document",
            (Self::Text, true) => "Düz metin",
            (Self::Text, false) => "Plain text",
            (Self::Gzip, true) => "Gzip sıkıştırmalı",
            (Self::Gzip, false) => "Gzip stream",
            (Self::Sqlite, true) => "SQLite 3 veritabanı",
            (Self::Sqlite, false) => "SQLite 3 database",
            (Self::Elf, true) => "ELF ikili yapısı",
            (Self::Elf, false) => "ELF binary",
            (Self::Pe, true) => "Windows PE çalıştırılabilir",
            (Self::Pe, false) => "Windows PE binary",
            (Self::Riff, true) => "RIFF medya kapsayıcısı",
            (Self::Riff, false) => "RIFF container",
            (Self::IsoBmff, true) => "ISO BMFF / MP4 kapsayıcısı",
            (Self::IsoBmff, false) => "ISO BMFF / MP4 container",
            (Self::Ole2, true) => "OLE2 bileşik belge",
            (Self::Ole2, false) => "OLE2 compound document",
            (Self::Tar, true) => "TAR arşivi",
            (Self::Tar, false) => "TAR archive",
            (Self::Pdf, true) => "PDF tabanlı",
            (Self::Pdf, false) => "PDF-based",
        }
    }
}

/// Localized identification and encyclopedia card for a file or extension.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FileTypeInfo {
    /// Matched lowercase extension without leading dot (empty when extensionless).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ext: String,
    /// Localized format name (e.g. `"Android Uygulama Paketi"`).
    pub name: String,
    /// Expanded acronym or formal standard title when distinct from `name`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub full_name: String,
    /// Localized concise explanation of what the format stores or is used for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// Creator, vendor, or standards organization (e.g. `"Google / AOSP"`, `"Autodesk"`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub developer: String,
    /// Registered or conventional media type.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mime: String,
    /// Localized container/framing family when applicable (e.g. `"ZIP kapsayıcısı"`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub container: String,
    /// Format identified from the file's magic header bytes, if any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub magic_name: String,
    /// True when the file's magic header bytes contradict its filename extension.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub magic_mismatch: bool,
}
