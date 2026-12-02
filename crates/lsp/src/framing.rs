use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::TransportError;

const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

pub(crate) async fn read_frame<R>(reader: &mut R) -> Result<Option<Value>, TransportError>
where
    R: AsyncBufRead + Unpin,
{
    let Some(length) = read_content_length(reader).await? else {
        return Ok(None);
    };
    if length > MAX_FRAME_BYTES {
        return Err(TransportError::FrameTooLarge);
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).await?;
    Ok(Some(serde_json::from_slice(&body)?))
}

async fn read_content_length<R>(reader: &mut R) -> Result<Option<usize>, TransportError>
where
    R: AsyncBufRead + Unpin,
{
    let mut content_length = None;
    let mut saw_input = false;
    let mut header = String::new();
    loop {
        header.clear();
        if reader.read_line(&mut header).await? == 0 {
            if !saw_input {
                return Ok(None);
            }
            return Err(TransportError::Io(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "truncated LSP headers",
            )));
        }
        saw_input = true;
        let line = header.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some(length) = parse_content_length(line)? {
            content_length = Some(length);
        }
    }
    content_length
        .ok_or(TransportError::MissingContentLength)
        .map(Some)
}

fn parse_content_length(line: &str) -> Result<Option<usize>, TransportError> {
    let Some((name, value)) = line.split_once(':') else {
        return Ok(None);
    };
    if !name.eq_ignore_ascii_case("Content-Length") {
        return Ok(None);
    }
    value
        .trim()
        .parse::<usize>()
        .map(Some)
        .map_err(|_| TransportError::InvalidContentLength)
}

pub(crate) async fn write_frame<W>(writer: &mut W, value: &Value) -> Result<(), TransportError>
where
    W: AsyncWrite + Unpin,
{
    let body = serde_json::to_vec(value)?;
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    writer.write_all(header.as_bytes()).await?;
    writer.write_all(&body).await?;
    writer.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests;
