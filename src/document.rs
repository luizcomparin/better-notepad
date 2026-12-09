//! Núcleo portátil: converte entre os bytes do arquivo e texto com '\n'.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::UNIX_EPOCH;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// Windows-1252, o "ANSI" do Windows em português.
    Ansi,
}

impl Encoding {
    pub const ALL: [Encoding; 5] = [
        Encoding::Utf8,
        Encoding::Utf8Bom,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
        Encoding::Ansi,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 com BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Ansi => "ANSI",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eol {
    CrLf,
    Lf,
    Cr,
}

impl Eol {
    pub const ALL: [Eol; 3] = [Eol::CrLf, Eol::Lf, Eol::Cr];

    pub fn label(self) -> &'static str {
        match self {
            Eol::CrLf => "Windows (CRLF)",
            Eol::Lf => "Unix (LF)",
            Eol::Cr => "Macintosh (CR)",
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Eol::CrLf => "\r\n",
            Eol::Lf => "\n",
            Eol::Cr => "\r",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub encoding: Encoding,
    pub eol: Eol,
    /// O arquivo misturava quebras de linha; ao salvar, todas viram `eol`.
    pub mixed_eol: bool,
}

impl Default for Format {
    fn default() -> Self {
        Format { encoding: Encoding::Utf8, eol: Eol::CrLf, mixed_eol: false }
    }
}

/// O texto tem caracteres que não existem na codificação escolhida.
#[derive(Debug, PartialEq, Eq)]
pub struct Unrepresentable;

/// O que não for Unicode válido é lido como ANSI, byte a byte, sem perda.
/// Devolve `None` se houver caracteres nulos (arquivo binário), que o editor não preserva.
pub fn decode(bytes: &[u8]) -> Option<(String, Format)> {
    let (raw, encoding) = decode_unicode(bytes)
        .unwrap_or_else(|| (bytes.iter().map(|&b| ansi_to_char(b)).collect(), Encoding::Ansi));
    if raw.contains('\0') {
        return None;
    }
    let (eol, mixed_eol) = detect_eol(&raw);
    let text = if raw.contains('\r') { raw.replace("\r\n", "\n").replace('\r', "\n") } else { raw };
    Some((text, Format { encoding, eol, mixed_eol }))
}

pub fn encode(text: &str, format: Format) -> Result<Vec<u8>, Unrepresentable> {
    let text = text.replace('\n', format.eol.as_str());
    let utf16 = || [0xFEFF].into_iter().chain(text.encode_utf16());
    Ok(match format.encoding {
        Encoding::Utf8 => text.into_bytes(),
        Encoding::Utf8Bom => [b"\xEF\xBB\xBF", text.as_bytes()].concat(),
        Encoding::Utf16Le => utf16().flat_map(u16::to_le_bytes).collect(),
        Encoding::Utf16Be => utf16().flat_map(u16::to_be_bytes).collect(),
        Encoding::Ansi => text.chars().map(char_to_ansi).collect::<Option<_>>().ok_or(Unrepresentable)?,
    })
}

/// Identifica a versão de um arquivo, para notar se outro programa mexeu nele.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// Nanossegundos desde 1970.
    pub modified_at: i64,
    pub size: i64,
}

pub fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).unwrap_or_default();
    Some(Stamp { modified_at: modified.as_nanos() as i64, size: metadata.len() as i64 })
}

pub fn read_file(path: &Path) -> io::Result<(String, Format)> {
    decode(&fs::read(path)?)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "O arquivo é binário, não texto."))
}

/// Grava no próprio arquivo, preservando permissões e links. O espaço é reservado
/// antes da escrita, para que disco cheio não destrua o conteúdo anterior.
pub fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create(true).truncate(false).open(path)?;
    let len = bytes.len() as u64;
    if len > file.metadata()?.len() {
        file.set_len(len)?;
    }
    file.write_all(bytes)?;
    file.set_len(len)?;
    file.sync_all()
}

fn decode_unicode(bytes: &[u8]) -> Option<(String, Encoding)> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return Some((std::str::from_utf8(rest).ok()?.to_owned(), Encoding::Utf8Bom));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return Some((decode_utf16(rest, u16::from_le_bytes)?, Encoding::Utf16Le));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return Some((decode_utf16(rest, u16::from_be_bytes)?, Encoding::Utf16Be));
    }
    Some((std::str::from_utf8(bytes).ok()?.to_owned(), Encoding::Utf8))
}

fn decode_utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units = bytes.as_chunks::<2>().0.iter().map(|c| unit([c[0], c[1]]));
    char::decode_utf16(units).collect::<Result<_, _>>().ok()
}

/// Quebra de linha mais comum e se há mais de um tipo.
fn detect_eol(text: &str) -> (Eol, bool) {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    let cr = text.matches('\r').count() - crlf;
    let eol = if crlf >= lf && crlf >= cr {
        Eol::CrLf
    } else if lf >= cr {
        Eol::Lf
    } else {
        Eol::Cr
    };
    (eol, [crlf, lf, cr].iter().filter(|&&n| n > 0).count() > 1)
}

/// Bytes 0x80 a 0x9F do Windows-1252; os cinco sem uso ficam como controles C1.
const ANSI_HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];

fn ansi_to_char(b: u8) -> char {
    match b {
        0x80..=0x9F => ANSI_HIGH[(b - 0x80) as usize],
        _ => b as char,
    }
}

fn char_to_ansi(c: char) -> Option<u8> {
    match c as u32 {
        n @ (0..=0x7F | 0xA0..=0xFF) => Some(n as u8),
        _ => ANSI_HIGH.iter().position(|&h| h == c).map(|i| 0x80 + i as u8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_encoding_and_eol_round_trips() {
        for encoding in Encoding::ALL {
            for eol in Eol::ALL {
                let format = Format { encoding, eol, mixed_eol: false };
                let text = "ação €\n\nfim\n";
                let bytes = encode(text, format).unwrap();
                assert_eq!(decode(&bytes), Some((text.to_owned(), format)));
            }
        }
    }

    #[test]
    fn invalid_unicode_is_preserved_as_ansi() {
        let every_byte: Vec<u8> = (1..=255).filter(|b| !b"\r\n".contains(b)).collect();
        for bytes in [&every_byte[..], b"\xFF\xFEa", b"\xFF\xFEa\xD8", b"\xEF\xBB\xBF\xFF"] {
            let (text, format) = decode(bytes).unwrap();
            assert_eq!(format.encoding, Encoding::Ansi);
            assert_eq!(encode(&text, format).unwrap(), bytes);
        }
    }

    #[test]
    fn binary_is_refused_and_empty_is_default() {
        assert_eq!(decode(b"MZ\0\0"), None);
        assert_eq!(decode(b""), Some((String::new(), Format::default())));
    }

    #[test]
    fn mixed_eol_is_flagged() {
        let (text, format) = decode(b"a\nb\nc\r\nd\re").unwrap();
        assert_eq!(text, "a\nb\nc\nd\ne");
        assert_eq!((format.eol, format.mixed_eol), (Eol::Lf, true));
    }

    #[test]
    fn ansi_refuses_what_it_cannot_store() {
        let format = Format { encoding: Encoding::Ansi, ..Format::default() };
        assert_eq!(encode("😀", format), Err(Unrepresentable));
    }

    #[test]
    fn write_replaces_longer_and_shorter_content() {
        let path = std::env::temp_dir().join(format!("better-notepad-{}.txt", std::process::id()));
        for content in ["médio", "bem mais longo", "x", ""] {
            write_file(&path, content.as_bytes()).unwrap();
            assert_eq!(fs::read(&path).unwrap(), content.as_bytes());
        }
        fs::remove_file(path).unwrap();
    }
}
