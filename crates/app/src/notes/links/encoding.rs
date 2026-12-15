const fn literal(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/')
}

pub(super) fn encode(path: &str) -> String {
    let mut encoded = String::with_capacity(path.len());
    for byte in path.bytes() {
        if literal(byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            let digits = [byte >> 4, byte & 15]
                .into_iter()
                .filter_map(|digit| char::from_digit(u32::from(digit), 16))
                .map(|digit| digit.to_ascii_uppercase());
            encoded.extend(digits);
        }
    }
    encoded
}

pub(super) fn decode(path: &str) -> Option<String> {
    let mut bytes = path.bytes();
    let mut decoded = Vec::with_capacity(path.len());
    while let Some(byte) = bytes.next() {
        let value = match byte {
            b'%' => escaped_byte(&mut bytes)?,
            _ if literal(byte) => byte,
            _ => return None,
        };
        decoded.push(value);
    }
    String::from_utf8(decoded).ok()
}

fn escaped_byte(bytes: &mut std::str::Bytes<'_>) -> Option<u8> {
    let high = char::from(bytes.next()?).to_digit(16)?;
    let low = char::from(bytes.next()?).to_digit(16)?;
    u8::try_from(high << 4 | low).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_round_trips_utf8_and_markdown_delimiters() {
        // Arrange: путь содержит разделитель фрагмента и конец ссылки.
        let path = "src/я #(%).rs";

        // Act: подготавливаем путь для Markdown.
        let encoded = encode(path);

        // Assert: декодируем только один раз.
        assert_eq!(encoded, "src/%D1%8F%20%23%28%25%29.rs");
        assert_eq!(decode(&encoded).as_deref(), Some(path));
        assert_eq!(decode("%252F").as_deref(), Some("%2F"));
    }

    #[test]
    fn malformed_escapes_and_invalid_utf8_have_no_destination() {
        // Arrange: неполный код, неверные цифры и повреждённый UTF-8.
        for path in ["%", "%0", "%+1", "%GG", "%FF", "%D1", "%я"] {
            // Act: разбираем внешний адрес.
            let decoded = decode(path);

            // Assert: не подменяем ошибку другим путём.
            assert_eq!(decoded, None, "{path}");
        }
    }
}
