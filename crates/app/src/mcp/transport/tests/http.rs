use std::{collections::BTreeMap, fmt::Write, net::SocketAddrV4};

use anyhow::{Context, Result};
use serde_json::Value;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};

use super::{Server, TIMEOUT, VERSION};

pub(super) struct Request<'a> {
    pub address: SocketAddrV4,
    pub method: &'a str,
    pub path: &'a str,
    pub headers: BTreeMap<&'a str, String>,
    body: &'a str,
}

impl<'a> Request<'a> {
    pub(super) fn post(server: &Server, body: &'a str) -> Result<Self> {
        let url = server.url();
        let address: SocketAddrV4 = url
            .strip_prefix("http://")
            .and_then(|s| s.strip_suffix("/mcp"))
            .context("Неверный URL сервера MCP")?
            .parse()?;
        assert_eq!(*address.ip(), std::net::Ipv4Addr::LOCALHOST);
        assert_ne!(server.port(), 0);
        assert_eq!(address.port(), server.port());
        Ok(Self {
            address,
            method: "POST",
            path: "/mcp",
            headers: BTreeMap::from([
                ("Host", address.to_string()),
                ("Content-Type", "application/json".into()),
                ("Accept", "application/json, text/event-stream".into()),
                ("MCP-Protocol-Version", VERSION.into()),
            ]),
            body,
        })
    }

    pub(super) async fn send(&self) -> Result<TcpStream> {
        let mut head = format!(
            "{} {} HTTP/1.1\r\nConnection: close\r\n",
            self.method, self.path
        );
        for (name, value) in &self.headers {
            write!(head, "{name}: {value}\r\n")?;
        }
        write!(head, "Content-Length: {}\r\n\r\n", self.body.len())?;
        timeout(TIMEOUT, async {
            let mut stream = TcpStream::connect(self.address).await?;
            stream.write_all(head.as_bytes()).await?;
            stream.write_all(self.body.as_bytes()).await?;
            Ok(stream)
        })
        .await?
    }

    pub(super) async fn expect_status(&self, status: u16) -> Result<Response> {
        Response::read(self.send().await?, status).await
    }
}

pub(super) struct Response {
    head: String,
    pub body: String,
}

impl Response {
    pub(super) async fn read(mut stream: TcpStream, status: u16) -> Result<Self> {
        let mut raw = String::new();
        timeout(TIMEOUT, stream.read_to_string(&mut raw)).await??;
        let (head, body) = raw.split_once("\r\n\r\n").context("Нет ответа HTTP")?;
        let line = head.lines().next().context("Нет статуса HTTP")?;
        let code = line.split_whitespace().nth(1).context("Нет кода HTTP")?;
        assert_eq!(code.parse::<u16>()?, status, "{line}: {body}");
        Ok(Self {
            head: head.to_owned(),
            body: body.to_owned(),
        })
    }

    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    pub(super) fn json(&self) -> Result<Value> {
        let content_type = self.header("Content-Type").context("Нет Content-Type")?;
        assert_eq!(content_type.split(';').next(), Some("application/json"));
        Ok(serde_json::from_str(&self.body)?)
    }
}
