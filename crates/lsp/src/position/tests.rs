use super::*;

#[test]
fn byte_offsets_convert_to_every_negotiated_encoding() -> Result<(), PositionError> {
    let text = "aé€😀b";
    for (encoding, character) in [
        (PositionEncoding::Utf8, 10),
        (PositionEncoding::Utf16, 5),
        (PositionEncoding::Utf32, 4),
    ] {
        let position = offset_to_position(text, ByteOffset::new(10), encoding)?;
        assert_eq!(position, Position::new(0, character));
    }
    Ok(())
}

#[test]
fn positions_round_trip_multibyte_ranges() -> Result<(), PositionError> {
    let text = "aé€😀b";
    for (encoding, end) in [
        (PositionEncoding::Utf8, 11),
        (PositionEncoding::Utf16, 6),
        (PositionEncoding::Utf32, 5),
    ] {
        let range = Range::new(Position::new(0, 1), Position::new(0, end));
        let offsets = range_to_offsets(text, range, encoding)?;
        assert_eq!(offsets.start().get(), 1);
        assert_eq!(offsets.end().get(), 11);
    }
    Ok(())
}

#[test]
fn crlf_and_lf_advance_to_exact_line_starts() -> Result<(), PositionError> {
    let text = "a\r\nβ\nγ";
    assert_eq!(
        offset_to_position(text, ByteOffset::new(3), PositionEncoding::Utf16)?,
        Position::new(1, 0)
    );
    assert_eq!(
        offset_to_position(text, ByteOffset::new(6), PositionEncoding::Utf16)?,
        Position::new(2, 0)
    );

    let range = Range::new(Position::new(1, 0), Position::new(1, 1));
    let offsets = range_to_offsets(text, range, PositionEncoding::Utf16)?;
    assert_eq!(offsets.start().get(), 3);
    assert_eq!(offsets.end().get(), 5);
    Ok(())
}

#[test]
fn invalid_byte_offsets_are_rejected() {
    let text = "a\r\nβ\nγ";
    for offset in [2, 4, 9] {
        assert_eq!(
            offset_to_position(text, ByteOffset::new(offset), PositionEncoding::Utf8),
            Err(PositionError::InvalidByteOffset)
        );
    }
}

#[test]
fn invalid_positions_and_reversed_ranges_are_rejected() {
    for (text, range, encoding) in [
        (
            "😀",
            Range::new(Position::new(0, 1), Position::new(0, 1)),
            PositionEncoding::Utf16,
        ),
        (
            "a\nb",
            Range::new(Position::new(3, 0), Position::new(3, 0)),
            PositionEncoding::Utf8,
        ),
        (
            "ab",
            Range::new(Position::new(0, 2), Position::new(0, 1)),
            PositionEncoding::Utf8,
        ),
        (
            "a\r\nb",
            Range::new(Position::new(0, 2), Position::new(0, 2)),
            PositionEncoding::Utf8,
        ),
    ] {
        assert_eq!(
            range_to_offsets(text, range, encoding),
            Err(PositionError::InvalidPosition)
        );
    }
}
