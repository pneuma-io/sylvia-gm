//! The characters, personas, lorebooks and chats inside a ZIP, for a review.
//!
//! The archive is read by the reader Sylvia's own packages go through, after the same check of its
//! directory. A path inside it is only a label: nothing is ever written to one. An archive that
//! isn't understood completely is refused whole, and the player is asked to unpack it.

use crate::card_file::MAX_CARD_BYTES;
use std::collections::HashSet;
use std::path::Path;
use sylvia_domain::package_archive::zip_bounds::{
    preflight_zip_directory_source, validate_zip_compression, ZIP_DIRECTORY_BYTE_LIMIT,
};
use sylvia_domain::package_archive::zipfile::{owned_file_source, ReadError, ZipArchive, ZipInfo};
use sylvia_domain::{DomainError, DomainResult};

const LOCKED: &str = "This ZIP is locked with a password. Unpack it and choose the folder.";
const UNREADABLE: &str = "Sylvia couldn't read this ZIP. Unpack it and choose the folder.";

/// The bits of a member's flags that change nothing here: how hard it was squeezed, where its sizes
/// are written, and that its name is UTF-8.
const KNOWN_FLAGS: u16 = 0x0002 | 0x0004 | 0x0008 | 0x0800;
const ENCRYPTED: u16 = 0x0001 | 0x0040 | 0x2000;

/// What is read in SillyTavern's own data folder: the folders, how much further in, and the kinds of file.
/// The folders beside the characters hold their pictures, and each character's chats have their own.
pub(crate) const SILLYTAVERN_PARTS: [(&str, usize, &[&str]); 4] = [
    ("characters", 0, &["json", "png"]),
    ("worlds", 0, &["json"]),
    ("chats", 1, &["jsonl"]),
    ("group chats", 0, &["jsonl"]),
];

/// An open ZIP whose every file can be read.
pub(crate) struct Zip {
    archive: ZipArchive<'static>,
}

/// Where a file is, among the others in its ZIP or in a folder a browser listed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Place {
    /// Anywhere: its name says whether to read it.
    Any,
    /// Among the characters, lorebooks and chats of SillyTavern's own data folder.
    SillyTavern,
    /// In a part of an app's own folder that holds nothing to bring in, or a hidden one.
    Aside,
}

/// A file's extension in lower case, blank for one without.
pub(crate) fn extension(path: &Path) -> String {
    path.extension().map(|extension| extension.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn unreadable() -> DomainError {
    DomainError::value(UNREADABLE)
}

impl Zip {
    /// The ZIP at `path`, its directory checked and every file in it of a kind that can be read.
    pub(crate) fn open(path: &Path, most_files: usize) -> DomainResult<Self> {
        let source = std::fs::File::open(path)
            .map_err(|_| unreadable())
            .and_then(|file| owned_file_source(file).map_err(|_| unreadable()))?;
        preflight_zip_directory_source(source.as_ref(), most_files as u64, ZIP_DIRECTORY_BYTE_LIMIT)
            .map_err(|_| unreadable())?;
        let archive = ZipArchive::open_source(source).map_err(|_| unreadable())?;
        for file in archive.infos() {
            if file.flag_bits & ENCRYPTED != 0 {
                return Err(DomainError::value(LOCKED));
            }
            if file.flag_bits & !KNOWN_FLAGS != 0 || validate_zip_compression(file).is_err() {
                return Err(unreadable());
            }
        }
        Ok(Self { archive })
    }

    pub(crate) fn files(&self) -> &[ZipInfo] {
        self.archive.infos()
    }

    /// One file's bytes, which are exactly as many as the ZIP says and match its checksum. One over
    /// the limit for a file is cut just past it, for the reader to refuse in its own words.
    pub(crate) fn read(&self, index: usize) -> DomainResult<Vec<u8>> {
        let file = self.files().get(index).ok_or_else(unreadable)?;
        let mut bytes = Vec::new();
        let read = self.archive.read_chunks(file, 64 * 1024, |chunk| {
            bytes.extend_from_slice(chunk);
            if bytes.len() > MAX_CARD_BYTES {
                Err(())
            } else {
                Ok(())
            }
        });
        match read {
            Err(ReadError::Caller(())) => Ok(bytes),
            Ok(()) if bytes.len() as u64 == file.file_size => Ok(bytes),
            _ => Err(unreadable()),
        }
    }
}

/// `path`'s folders, the outermost first, each with its closing `/`. What holds them all is the first.
fn folders(path: &str) -> impl Iterator<Item = &str> {
    std::iter::once("").chain(path.match_indices('/').map(|(at, _)| &path[..=at]))
}

/// Where each file is, by the rules a folder on the disk goes through.
pub(crate) fn places<'a>(names: impl Iterator<Item = &'a str>) -> Vec<Place> {
    let paths: Vec<String> =
        names.map(|name| name.replace('\\', "/").trim_start_matches("./").to_owned()).collect();
    let all: HashSet<&str> = paths.iter().flat_map(|path| folders(path)).collect();
    let names: HashSet<&str> = paths.iter().map(String::as_str).collect();
    let holds = |folder: &str, part: &str| all.contains(format!("{folder}{part}/").as_str());
    let is_data = |folder: &str| ["characters", "worlds", "chats"].iter().all(|part| holds(folder, part));
    let data: HashSet<&str> = all.iter().copied().filter(|folder| is_data(folder)).collect();
    let is_program = |folder: &str| names.contains(format!("{folder}server.js").as_str());
    let program: HashSet<&str> =
        all.iter().copied().filter(|folder| is_program(folder) && holds(folder, "data")).collect();
    paths
        .iter()
        .map(|path| {
            for folder in folders(path) {
                let rest = &path[folder.len()..];
                if data.contains(folder) {
                    let read = SILLYTAVERN_PARTS.iter().any(|(part, deeper, kinds)| {
                        let inside = rest.strip_prefix(part).and_then(|inside| inside.strip_prefix('/'));
                        inside.is_some_and(|name| {
                            name.matches('/').count() <= *deeper
                                && kinds.contains(&extension(Path::new(name)).as_str())
                        })
                    });
                    return if read { Place::SillyTavern } else { Place::Aside };
                }
                let next = rest.split_once('/').map_or("", |(next, _)| next);
                let hidden = next == "node_modules" || (next.starts_with('.') && next != "..");
                if hidden || (program.contains(folder) && !rest.starts_with("data/")) {
                    return Place::Aside;
                }
            }
            Place::Any
        })
        .collect()
}
