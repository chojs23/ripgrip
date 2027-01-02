//! Reads and writes text files in the encoding and with the line breaks that they have.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

use encoding_rs::{EUC_KR, Encoding, SHIFT_JIS, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{DbError, ErrorKind, Result, csv::ENCODINGS};

/// Writes into a file of the user, which keeps its rights, its owner and its links. A full disk or a crash in the middle
/// would leave half of it, so the new content is also in a file beside it until that is over.
pub fn write_over(path: &Path, content: &[u8]) -> io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name: String = name.chars().take(60).collect();
    let copy = path.with_file_name(format!(".{name}.{}.tmp", &Uuid::new_v4().simple().to_string()[..8]));
    let mut file = match File::create_new(&copy) {
        Ok(file) => file,
        Err(error) if matches!(error.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded) => {
            return Err(error);
        }
        // The user may only be allowed to change the file, and not its folder.
        Err(_) => return fs::write(path, content),
    };
    if let Err(error) = file.write_all(content).and_then(|()| file.sync_all()) {
        let _ = fs::remove_file(&copy);
        return Err(error);
    }
    let mut file = File::create(path).inspect_err(|_| _ = fs::remove_file(&copy))?;
    if let Err(error) = file.write_all(content).and_then(|()| file.sync_all()) {
        // There was no room for both. The copy is complete, so it takes the place of the file.
        let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        let rights = file.metadata().and_then(|about| fs::set_permissions(&copy, about.permissions()));
        drop(file);
        let replaced = rights.and_then(|()| fs::rename(&copy, real));
        let problem = |_| io::Error::new(error.kind(), format!("{error}\nThe text is in {}", copy.display()));
        return replaced.map_err(problem);
    }
    let _ = fs::remove_file(&copy);
    Ok(())
}

/// In the settings, this has the name that the user sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "String", from = "String")]
pub struct Charset {
    pub encoding: &'static Encoding,
    /// Whether the file starts with the mark that names its encoding.
    pub has_bom: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LineBreak {
    Lf,
    CrLf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextFormat {
    pub charset: Charset,
    pub line_break: LineBreak,
}

impl Charset {
    pub const UTF_8: Charset = Charset { encoding: UTF_8, has_bom: false };

    /// Those that the user can choose.
    pub const ALL: [Charset; 6] = [
        Charset::UTF_8,
        Charset { encoding: UTF_8, has_bom: true },
        Charset { encoding: UTF_16LE, has_bom: true },
        Charset { encoding: EUC_KR, has_bom: false },
        Charset { encoding: SHIFT_JIS, has_bom: false },
        Charset { encoding: WINDOWS_1252, has_bom: false },
    ];

    pub fn label(self) -> String {
        let name = self.encoding.name();
        // The others have no such mark, and UTF-16 always has it.
        if self.has_bom && self.encoding == UTF_8 { format!("{name} BOM") } else { name.to_owned() }
    }

    /// Reads a file with the line breaks that it has. Without a charset, the bytes tell it.
    pub(crate) fn decode(bytes: &[u8], charset: Option<Charset>) -> Result<(String, Charset)> {
        // Trying each encoding on a picture or a database would take long.
        if charset.is_none() && Encoding::for_bom(bytes).is_none() && bytes.contains(&0) {
            return Err(DbError::new(ErrorKind::Io, "This is not a text file"));
        }
        let charset = charset.unwrap_or_else(|| Charset::guess(bytes));
        let (text, has_errors) = charset.encoding.decode_with_bom_removal(bytes);
        // Saving would write the replacements for what could not be read.
        if has_errors {
            return Err(DbError::new(ErrorKind::Io, format!("The file is not {}", charset.encoding.name())));
        }
        if text.contains('\0') {
            return Err(DbError::new(ErrorKind::Io, "This is not a text file"));
        }
        Ok((text.into_owned(), charset))
    }

    fn guess(bytes: &[u8]) -> Self {
        if let Some((encoding, _)) = Encoding::for_bom(bytes) {
            return Self { encoding, has_bom: true };
        }
        if std::str::from_utf8(bytes).is_ok() {
            return Self::UTF_8;
        }
        let mut others = ENCODINGS.into_iter().skip(1);
        let fitting = others.find(|encoding| !encoding.decode_without_bom_handling(bytes).1);
        Self { encoding: fitting.unwrap_or(WINDOWS_1252), has_bom: false }
    }
}

impl From<Charset> for String {
    fn from(charset: Charset) -> Self {
        charset.label()
    }
}

impl From<String> for Charset {
    fn from(label: String) -> Self {
        Charset::ALL.into_iter().find(|charset| charset.label() == label).unwrap_or(Charset::UTF_8)
    }
}

impl LineBreak {
    pub const ALL: [LineBreak; 2] = [LineBreak::Lf, LineBreak::CrLf];

    pub fn label(self) -> &'static str {
        match self {
            LineBreak::Lf => "LF",
            LineBreak::CrLf => "CRLF",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            LineBreak::Lf => "\n",
            LineBreak::CrLf => "\r\n",
        }
    }
}

impl Default for TextFormat {
    fn default() -> Self {
        Self { charset: Charset::UTF_8, line_break: LineBreak::Lf }
    }
}

impl TextFormat {
    /// The text always has `\n` at the end of its lines. Without a charset, the bytes tell it.
    pub fn decode(bytes: &[u8], charset: Option<Charset>) -> Result<(String, Self)> {
        let (text, charset) = Charset::decode(bytes, charset)?;
        let windows = text.matches("\r\n").count();
        let line_break = match windows * 2 > text.matches('\n').count() {
            true => LineBreak::CrLf,
            false => LineBreak::Lf,
        };
        let text = if windows > 0 { text.replace("\r\n", "\n") } else { text };
        Ok((text, Self { charset, line_break }))
    }

    pub fn encode(self, text: &str) -> Result<Vec<u8>> {
        let text = match self.line_break {
            LineBreak::Lf => text.to_owned(),
            // Pasted text can have some already.
            LineBreak::CrLf => text.replace("\r\n", "\n").replace('\n', "\r\n"),
        };
        let Charset { encoding, has_bom } = self.charset;
        let mark = if has_bom { "\u{feff}" } else { "" };
        // The library only reads UTF-16.
        if encoding == UTF_16LE {
            return Ok(mark.encode_utf16().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect());
        }
        if encoding == UTF_16BE {
            return Ok(mark.encode_utf16().chain(text.encode_utf16()).flat_map(u16::to_be_bytes).collect());
        }
        let is_missing = |letter: &char| {
            let mut buffer = [0; 4];
            let letter: &str = letter.encode_utf8(&mut buffer);
            // For `¥`, Shift_JIS writes the byte of `\`.
            !letter.is_ascii() && encoding.decode_without_bom_handling(&encoding.encode(letter).0).0 != letter
        };
        if encoding != UTF_8
            && let Some(letter) = text.chars().find(is_missing)
        {
            let message = format!("{} has no letter {letter}. Choose another encoding", encoding.name());
            return Err(DbError::new(ErrorKind::Io, message));
        }
        Ok([mark.as_bytes(), &encoding.encode(&text).0].concat())
    }
}
