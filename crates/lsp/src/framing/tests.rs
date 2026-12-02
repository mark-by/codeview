use serde_json::json;
use tokio::io::BufReader;

use super::*;

#[tokio::test]
async fn reads_case_insensitive_content_length_and_json_body() -> Result<(), TransportError> {
    let body = json!({"jsonrpc": "2.0", "result": null}).to_string();
    let input = format!(
        "Content-Type: application/vscode-jsonrpc; charset=utf-8\r\ncontent-length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    let mut reader = BufReader::new(input.as_bytes());

    let frame = read_frame(&mut reader).await?;

    assert_eq!(frame, Some(json!({"jsonrpc": "2.0", "result": null})));
    Ok(())
}

#[tokio::test]
async fn clean_eof_returns_no_frame() -> Result<(), TransportError> {
    let mut reader = BufReader::new(&b""[..]);

    assert_eq!(read_frame(&mut reader).await?, None);
    Ok(())
}

#[tokio::test]
async fn malformed_frames_are_rejected() {
    let invalid_json = serde_json::from_slice::<Value>(b"{").expect_err("invalid JSON");
    let unexpected_eof = || {
        TransportError::Io(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "truncated",
        ))
    };
    for (input, expected) in [
        (
            "Content-Type: application/json\r\n\r\n",
            TransportError::MissingContentLength,
        ),
        (
            "Content-Length: nope\r\n\r\n",
            TransportError::InvalidContentLength,
        ),
        (
            "Content-Length: 16777217\r\n\r\n",
            TransportError::FrameTooLarge,
        ),
        ("Content-Type: application/json\r\n", unexpected_eof()),
        ("Content-Length: 5\r\n\r\n{", unexpected_eof()),
        (
            "Content-Length: 1\r\n\r\n{",
            TransportError::Json(invalid_json),
        ),
    ] {
        let mut reader = BufReader::new(input.as_bytes());
        let error = read_frame(&mut reader).await.expect_err("invalid frame");
        assert_eq!(
            std::mem::discriminant(&error),
            std::mem::discriminant(&expected)
        );
    }
}

#[tokio::test]
async fn writes_content_length_and_complete_body() -> Result<(), TransportError> {
    let value = json!({"jsonrpc": "2.0", "method": "initialized"});
    let body = serde_json::to_vec(&value)?;
    let mut output = Vec::new();

    write_frame(&mut output, &value).await?;

    let mut expected = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    expected.extend(body);
    assert_eq!(output, expected);
    Ok(())
}
