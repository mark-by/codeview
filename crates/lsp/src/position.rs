use codeview_model::{ByteOffset, TextRange};
use lsp_types::{Position, Range};

use crate::{PositionEncoding, PositionError};

pub(crate) fn offset_to_position(
    text: &str,
    offset: ByteOffset,
    encoding: PositionEncoding,
) -> Result<Position, PositionError> {
    let offset = usize::try_from(offset.get()).map_err(|_| PositionError::OffsetOverflow)?;
    if offset > text.len() || !text.is_char_boundary(offset) {
        return Err(PositionError::InvalidByteOffset);
    }
    let (line, line_start) = line_start_for_offset(text, offset)?;
    let prefix = text
        .get(line_start..offset)
        .ok_or(PositionError::InvalidByteOffset)?;
    Ok(Position::new(line, encoded_units(prefix, encoding)?))
}

fn line_start_for_offset(text: &str, offset: usize) -> Result<(u32, usize), PositionError> {
    let mut line = 0_u32;
    let mut line_start = 0_usize;
    let mut chars = text.char_indices();
    while let Some((index, character)) = chars.next() {
        if index >= offset {
            break;
        }
        let width = newline_width(text, index, character)?;
        if width == 0 {
            continue;
        }
        let end = index
            .checked_add(width)
            .ok_or(PositionError::OffsetOverflow)?;
        if offset < end {
            return Err(PositionError::InvalidByteOffset);
        }
        if width == 2 {
            chars.next();
        }
        line = line.checked_add(1).ok_or(PositionError::OffsetOverflow)?;
        line_start = end;
    }
    Ok((line, line_start))
}

pub(crate) fn range_to_offsets(
    text: &str,
    range: Range,
    encoding: PositionEncoding,
) -> Result<TextRange, PositionError> {
    let start = position_to_offset(text, range.start, encoding)?;
    let end = position_to_offset(text, range.end, encoding)?;
    if start > end {
        return Err(PositionError::InvalidPosition);
    }
    TextRange::new(start, end).map_err(|_| PositionError::InvalidPosition)
}

fn position_to_offset(
    text: &str,
    position: Position,
    encoding: PositionEncoding,
) -> Result<ByteOffset, PositionError> {
    let line_start = find_line_start(text, position.line)?;
    let suffix = text
        .get(line_start..)
        .ok_or(PositionError::InvalidPosition)?;
    let relative = encoded_offset(suffix, position.character, encoding)?;
    let offset = line_start
        .checked_add(relative)
        .ok_or(PositionError::OffsetOverflow)?;
    Ok(ByteOffset::new(
        u32::try_from(offset).map_err(|_| PositionError::OffsetOverflow)?,
    ))
}

fn encoded_offset(
    suffix: &str,
    target: u32,
    encoding: PositionEncoding,
) -> Result<usize, PositionError> {
    let mut units = 0_u32;
    let mut offset = 0_usize;
    for character in suffix.chars() {
        if units == target || matches!(character, '\r' | '\n') {
            break;
        }
        let next = units
            .checked_add(character_units(character, encoding))
            .ok_or(PositionError::OffsetOverflow)?;
        if next > target {
            return Err(PositionError::InvalidPosition);
        }
        units = next;
        offset = offset
            .checked_add(character.len_utf8())
            .ok_or(PositionError::OffsetOverflow)?;
    }
    if units != target {
        return Err(PositionError::InvalidPosition);
    }
    Ok(offset)
}

fn find_line_start(text: &str, target: u32) -> Result<usize, PositionError> {
    if target == 0 {
        return Ok(0);
    }
    let mut line = 0_u32;
    let mut chars = text.char_indices();
    while let Some((index, character)) = chars.next() {
        let width = newline_width(text, index, character)?;
        if width == 0 {
            continue;
        }
        let end = index
            .checked_add(width)
            .ok_or(PositionError::OffsetOverflow)?;
        line = line.checked_add(1).ok_or(PositionError::OffsetOverflow)?;
        if width == 2 {
            chars.next();
        }
        if line == target {
            return Ok(end);
        }
    }
    Err(PositionError::InvalidPosition)
}

fn newline_width(text: &str, index: usize, character: char) -> Result<usize, PositionError> {
    match character {
        '\n' => Ok(1),
        '\r' => {
            let suffix = text.get(index..).ok_or(PositionError::InvalidPosition)?;
            Ok(if suffix.starts_with("\r\n") { 2 } else { 1 })
        }
        _ => Ok(0),
    }
}

fn encoded_units(text: &str, encoding: PositionEncoding) -> Result<u32, PositionError> {
    let units = match encoding {
        PositionEncoding::Utf8 => u32::try_from(text.len()).ok(),
        PositionEncoding::Utf32 => u32::try_from(text.chars().count()).ok(),
        PositionEncoding::Utf16 => text.chars().try_fold(0_u32, |units, character| {
            units.checked_add(character_units(character, encoding))
        }),
    };
    units.ok_or(PositionError::OffsetOverflow)
}

const fn character_units(character: char, encoding: PositionEncoding) -> u32 {
    match encoding {
        PositionEncoding::Utf8 => utf8_units(character),
        PositionEncoding::Utf16 => utf16_units(character),
        PositionEncoding::Utf32 => 1,
    }
}

const fn utf8_units(character: char) -> u32 {
    match character.len_utf8() {
        1 => 1,
        2 => 2,
        3 => 3,
        _ => 4,
    }
}

const fn utf16_units(character: char) -> u32 {
    match character.len_utf16() {
        1 => 1,
        _ => 2,
    }
}

#[cfg(test)]
mod tests;
