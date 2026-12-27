/*
 * Copyright (C) 2017 Genymobile
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! Minimal reader of ZIP archives, sufficient for the ones containing the platform tools.
//!
//! Only the files stored without compression or compressed by "deflate" are supported: no
//! encryption, no archive bigger than 4 GB.

use byteorder::{ByteOrder, LittleEndian};
use miniz_oxide::inflate;

const END_OF_CENTRAL_DIRECTORY: &[u8] = b"PK\x05\x06";
const CENTRAL_DIRECTORY_HEADER: &[u8] = b"PK\x01\x02";
const LOCAL_FILE_HEADER: &[u8] = b"PK\x03\x04";
const END_OF_CENTRAL_DIRECTORY_SIZE: usize = 22;
const CENTRAL_DIRECTORY_HEADER_SIZE: usize = 46;
const LOCAL_FILE_HEADER_SIZE: usize = 30;

const METHOD_STORED: u16 = 0;
const METHOD_DEFLATED: u16 = 8;
const FLAG_ENCRYPTED: u16 = 1;

// far more than any file of the platform tools (same value as in the Java version)
const MAX_FILE_SIZE: usize = 100 * 1024 * 1024;

pub struct ZipArchive<'a> {
    data: &'a [u8],
    entries: Vec<Entry>,
}

struct Entry {
    name: String,
    flags: u16,
    method: u16,
    crc: u32,
    compressed_size: usize,
    size: usize,
    offset: usize,
}

impl<'a> ZipArchive<'a> {
    /// Read the list of files.
    pub fn parse(data: &'a [u8]) -> Result<Self, String> {
        let invalid = || String::from("this is not a valid ZIP file");
        // it is at the end of the archive, only followed by an optional comment
        let end = data
            .windows(END_OF_CENTRAL_DIRECTORY_SIZE)
            .rposition(|window| window.starts_with(END_OF_CENTRAL_DIRECTORY))
            .ok_or_else(invalid)?;
        let count = LittleEndian::read_u16(&data[end + 10..]);
        let mut position = LittleEndian::read_u32(&data[end + 16..]) as usize;

        let mut entries = Vec::new();
        for _ in 0..count {
            let header = slice(data, position, CENTRAL_DIRECTORY_HEADER_SIZE)
                .filter(|header| header.starts_with(CENTRAL_DIRECTORY_HEADER))
                .ok_or_else(invalid)?;
            let u16_at = |offset| LittleEndian::read_u16(&header[offset..]);
            let u32_at = |offset| LittleEndian::read_u32(&header[offset..]);
            let name_length = usize::from(u16_at(28));
            let name = slice(data, position + CENTRAL_DIRECTORY_HEADER_SIZE, name_length)
                .ok_or_else(invalid)?;
            entries.push(Entry {
                name: String::from_utf8_lossy(name).into_owned(),
                flags: u16_at(8),
                method: u16_at(10),
                crc: u32_at(16),
                compressed_size: u32_at(20) as usize,
                size: u32_at(24) as usize,
                offset: u32_at(42) as usize,
            });
            let extra_length = usize::from(u16_at(30));
            let comment_length = usize::from(u16_at(32));
            position += CENTRAL_DIRECTORY_HEADER_SIZE + name_length + extra_length + comment_length;
        }
        Ok(Self { data, entries })
    }

    /// Return the content of a file, or `None` if the archive does not contain it.
    ///
    /// If there are several files having this name, this is an error: the programs do not all extract
    /// the same one.
    pub fn read(&self, name: &str) -> Option<Result<Vec<u8>, String>> {
        let mut entries = self.entries.iter().filter(|entry| entry.name == name);
        let entry = entries.next()?;
        let result = if entries.next().is_some() {
            Err(String::from("the archive contains it several times"))
        } else {
            self.read_entry(entry)
        };
        Some(result.map_err(|err| format!("could not extract {}: {}", name, err)))
    }

    fn read_entry(&self, entry: &Entry) -> Result<Vec<u8>, String> {
        let corrupted = || String::from("the archive is corrupted");
        if entry.flags & FLAG_ENCRYPTED != 0 {
            return Err(String::from("it is encrypted"));
        }
        if entry.size > MAX_FILE_SIZE {
            return Err(String::from("it is too big"));
        }
        let header = slice(self.data, entry.offset, LOCAL_FILE_HEADER_SIZE)
            .filter(|header| header.starts_with(LOCAL_FILE_HEADER))
            .ok_or_else(corrupted)?;
        let name_length = usize::from(LittleEndian::read_u16(&header[26..]));
        let extra_length = usize::from(LittleEndian::read_u16(&header[28..]));
        let start = entry.offset + LOCAL_FILE_HEADER_SIZE + name_length + extra_length;
        let compressed = slice(self.data, start, entry.compressed_size).ok_or_else(corrupted)?;
        let content = match entry.method {
            METHOD_STORED => compressed.to_vec(),
            METHOD_DEFLATED => inflate::decompress_to_vec_with_limit(compressed, entry.size)
                .map_err(|_| corrupted())?,
            method => return Err(format!("unsupported compression method {}", method)),
        };
        if content.len() != entry.size || crc32(&content) != entry.crc {
            return Err(corrupted());
        }
        Ok(content)
    }
}

fn slice(data: &[u8], start: usize, length: usize) -> Option<&[u8]> {
    data.get(start..start.checked_add(length)?)
}

fn crc32(data: &[u8]) -> u32 {
    let table: [u32; 256] = std::array::from_fn(|i| {
        (0..8).fold(i as u32, |crc, _| {
            (crc >> 1) ^ if crc & 1 != 0 { 0xedb8_8320 } else { 0 }
        })
    });
    !data.iter().fold(!0u32, |crc, &byte| {
        (crc >> 8) ^ table[usize::from(crc as u8 ^ byte)]
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use miniz_oxide::deflate;

    /// Create an archive. The files are compressed if `method` is `METHOD_DEFLATED`.
    fn create_archive_with_method(files: &[(&str, &[u8])], method: u16) -> Vec<u8> {
        let u16_bytes = |value: usize| (value as u16).to_le_bytes();
        let u32_bytes = |value: usize| (value as u32).to_le_bytes();
        let mut data = Vec::new();
        let mut directory = Vec::new();
        for (name, content) in files {
            let compressed = if method == METHOD_DEFLATED {
                deflate::compress_to_vec(content, 6)
            } else {
                content.to_vec()
            };
            // the fields which are common to both headers
            let mut common = Vec::new();
            common.extend_from_slice(&[20, 0, 0, 0]); // version and flags
            common.extend_from_slice(&method.to_le_bytes());
            common.extend_from_slice(&[0; 4]); // date
            common.extend_from_slice(&crc32(content).to_le_bytes());
            common.extend_from_slice(&u32_bytes(compressed.len()));
            common.extend_from_slice(&u32_bytes(content.len()));
            common.extend_from_slice(&u16_bytes(name.len()));

            directory.extend_from_slice(CENTRAL_DIRECTORY_HEADER);
            directory.extend_from_slice(&[20, 0]);
            directory.extend_from_slice(&common);
            directory.extend_from_slice(&[2, 0, 1, 0]); // length of the extra field and of the comment
            directory.extend_from_slice(&[0; 8]);
            directory.extend_from_slice(&u32_bytes(data.len()));
            directory.extend_from_slice(name.as_bytes());
            directory.extend_from_slice(b"xxc");

            data.extend_from_slice(LOCAL_FILE_HEADER);
            data.extend_from_slice(&common);
            data.extend_from_slice(&[4, 0]); // the extra field may have another length here
            data.extend_from_slice(name.as_bytes());
            data.extend_from_slice(b"xxxx");
            data.extend_from_slice(&compressed);
        }
        let offset = data.len();
        data.extend_from_slice(&directory);
        data.extend_from_slice(END_OF_CENTRAL_DIRECTORY);
        data.extend_from_slice(&[0; 4]);
        data.extend_from_slice(&u16_bytes(files.len()));
        data.extend_from_slice(&u16_bytes(files.len()));
        data.extend_from_slice(&u32_bytes(directory.len()));
        data.extend_from_slice(&u32_bytes(offset));
        data.extend_from_slice(&[7, 0]);
        data.extend_from_slice(b"comment");
        data
    }

    pub fn create_archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        create_archive_with_method(files, METHOD_DEFLATED)
    }

    #[test]
    fn checksum() {
        assert_eq!(0xcbf4_3926, crc32(b"123456789"));
        assert_eq!(0, crc32(b""));
    }

    #[test]
    fn read_files() {
        let big = b"0123456789".repeat(10000);
        let files: &[(&str, &[u8])] = &[("dir/", b""), ("dir/a", &big), ("b", b"content")];
        for method in [METHOD_STORED, METHOD_DEFLATED] {
            let data = create_archive_with_method(files, method);
            let archive = ZipArchive::parse(&data).unwrap();
            assert_eq!(big, archive.read("dir/a").unwrap().unwrap());
            assert_eq!(b"content", &archive.read("b").unwrap().unwrap()[..]);
            assert!(archive.read("a").is_none());
        }
    }

    #[test]
    fn duplicate_files() {
        let data = create_archive(&[("a", b"1"), ("b", b"2"), ("a", b"1")]);
        let archive = ZipArchive::parse(&data).unwrap();
        let err = archive.read("a").unwrap().unwrap_err();
        assert!(err.contains("several times"), "{}", err);
        assert_eq!(b"2", &archive.read("b").unwrap().unwrap()[..]);
    }

    #[test]
    fn too_big_file() {
        // it must be refused before being decompressed, so its actual size does not matter
        let mut data = create_archive(&[("a", b"content")]);
        let header = data
            .windows(CENTRAL_DIRECTORY_HEADER.len())
            .position(|window| window == CENTRAL_DIRECTORY_HEADER)
            .unwrap();
        let mut read_with_size = |size: usize| {
            LittleEndian::write_u32(&mut data[header + 24..], size as u32);
            let archive = ZipArchive::parse(&data).unwrap();
            archive.read("a").unwrap()
        };
        assert!(read_with_size(b"content".len()).is_ok());
        let err = read_with_size(MAX_FILE_SIZE + 1).unwrap_err();
        assert!(err.contains("too big"), "{}", err);
        // the announced size is not the actual one
        let err = read_with_size(MAX_FILE_SIZE).unwrap_err();
        assert!(err.contains("corrupted"), "{}", err);
    }

    /// The other tests only read the archives created here: this one has been created by Python.
    #[test]
    fn read_archive_created_by_another_program() {
        let data = include_bytes!("../../testdata/platform-tools.zip");
        let archive = ZipArchive::parse(data).unwrap();
        let expected = "fake adb for the tests\n".repeat(100).into_bytes();
        assert_eq!(
            expected,
            archive.read("platform-tools/adb").unwrap().unwrap()
        );
        // not compressed
        let expected = b"fake notice\n".to_vec();
        let name = "platform-tools/NOTICE.txt";
        assert_eq!(expected, archive.read(name).unwrap().unwrap());
    }

    #[test]
    fn invalid_archives() {
        assert!(ZipArchive::parse(b"").is_err());
        assert!(ZipArchive::parse(&b"<html>Not found</html>".repeat(100)).is_err());

        let content = b"0123456789".repeat(100);
        let valid = create_archive(&[("a", &content)]);
        // nothing may panic, and corrupted data must not be extracted
        for length in 0..valid.len() {
            if let Ok(archive) = ZipArchive::parse(&valid[..length]) {
                let _ = archive.read("a");
            }
        }
        for i in 0..valid.len() {
            let mut corrupted = valid.clone();
            corrupted[i] ^= 0xff;
            if let Ok(archive) = ZipArchive::parse(&corrupted) {
                if let Some(Ok(extracted)) = archive.read("a") {
                    assert!(extracted == content, "corrupted at {}", i);
                }
            }
        }
    }
}
