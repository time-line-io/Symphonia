// Symphonia
// Copyright (c) 2019-2026 The Project Symphonia Developers.
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::io;

use symphonia_core::io::{MediaSourceStream, ReadBytes, SeekBuffered};

const TAG_HEADER_SIZE: usize = 32;
const HEADER_FLAGS: u32 = 0xa000_0000;

/// Check for a trailing APEv2 header at an MPEG frame boundary. Even a truncated tag can contain
/// cover art that looks like another frame. Leave the bytes available to callers of `into_inner`.
pub(crate) fn is_apev2_header(reader: &mut MediaSourceStream<'_>) -> io::Result<bool> {
    reader.ensure_seekback_buffer(TAG_HEADER_SIZE);
    let position = reader.pos();
    let result = read_apev2_header(reader);
    reader.seek_buffered(position);

    match result {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        result => result,
    }
}

fn read_apev2_header(reader: &mut MediaSourceStream<'_>) -> io::Result<bool> {
    if reader.read_quad_bytes()? != *b"APET"
        || reader.read_quad_bytes()? != *b"AGEX"
        || reader.read_u32()? != 2000
    {
        return Ok(false);
    }

    let size = reader.read_u32()?;
    let _item_count = reader.read_u32()?;
    let flags = reader.read_u32()?;
    let reserved = reader.read_u64()?;

    Ok(size >= TAG_HEADER_SIZE as u32 && flags & HEADER_FLAGS == HEADER_FLAGS && reserved == 0)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read};

    use symphonia_core::formats::{FormatOptions, FormatReader};
    use symphonia_core::io::{MediaSource, ReadOnlySource};

    use super::*;
    use crate::MpaReader;

    fn audio() -> Vec<u8> {
        let mut frame = [0; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
        frame.repeat(3)
    }

    fn apev2_header(flags: u32) -> Vec<u8> {
        let mut tag = b"APETAGEX".to_vec();
        tag.extend(2000u32.to_le_bytes());
        tag.extend(160u32.to_le_bytes());
        tag.extend(1u32.to_le_bytes());
        tag.extend(flags.to_le_bytes());
        tag.extend([0u8; 8]);
        tag
    }

    #[test]
    fn trailing_apev2_payload_is_not_demuxed() {
        for complete in [false, true] {
            let mut tag = apev2_header(HEADER_FLAGS);
            tag.extend(102u32.to_le_bytes());
            tag.extend(2u32.to_le_bytes());
            tag.extend(b"COVER ART (FRONT)\0");
            tag.extend(b"\0\xff\xe2\x1b\x1a");
            tag.resize(160, 0);
            if complete {
                tag.extend(apev2_header(0x8000_0000));
            } else {
                tag.truncate(145);
            }

            for seekable in [false, true] {
                let bytes = [audio(), tag.clone()].concat();
                let cursor = Cursor::new(bytes);
                let source: Box<dyn MediaSource> =
                    if seekable { Box::new(cursor) } else { Box::new(ReadOnlySource::new(cursor)) };
                let mut reader = MpaReader::try_new(
                    MediaSourceStream::new(source, Default::default()),
                    FormatOptions::default(),
                )
                .unwrap();

                for _ in 0..3 {
                    assert_eq!(reader.next_packet().unwrap().unwrap().data.len(), 417);
                }
                assert!(reader.next_packet().unwrap().is_none());
                assert!(reader.next_packet().unwrap().is_none());

                let mut remaining = Vec::new();
                Box::new(reader).into_inner().read_to_end(&mut remaining).unwrap();
                assert_eq!(remaining, tag);
            }
        }
    }

    #[test]
    fn invalid_apev2_header_does_not_hide_audio() {
        let bytes = [audio(), apev2_header(0), audio()].concat();
        let source = Box::new(Cursor::new(bytes));
        let mut reader = MpaReader::try_new(
            MediaSourceStream::new(source, Default::default()),
            FormatOptions::default(),
        )
        .unwrap();

        for _ in 0..6 {
            assert_eq!(reader.next_packet().unwrap().unwrap().data.len(), 417);
        }
        assert!(reader.next_packet().unwrap().is_none());
    }
}
