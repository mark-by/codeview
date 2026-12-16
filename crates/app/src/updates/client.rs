use std::fs::File;
use std::io::{Read, Seek, Write};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use url::Url;

#[cfg(test)]
mod tests;

pub(super) const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_PACKAGE: u64 = 512 * 1024 * 1024;

pub(super) struct Verified(File, Version);

impl Verified {
    pub(super) fn into_parts(self) -> (File, Version) {
        (self.0, self.1)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Transfer {
    pub(super) received: u64,
    pub(super) total: Option<u64>,
}

impl Transfer {
    pub(super) fn percent(self) -> Option<u8> {
        let value = self.received.saturating_mul(100).checked_div(self.total?)?;
        u8::try_from(value.min(100)).ok()
    }
}

impl Release {
    pub(super) fn download(&self, progress: impl FnMut(Transfer)) -> Result<Verified> {
        let mut response = agent(600)
            .get(self.url.as_str())
            .header("Accept", "application/octet-stream")
            .call()?;
        ensure!(response.status() == 200);
        let length = response
            .headers()
            .get("content-length")
            .map(|value| value.to_str()?.parse::<u64>().map_err(anyhow::Error::from))
            .transpose()?;
        ensure!(self.size.is_none() || length.is_none() || self.size == length);
        let body = (response.body_mut().as_reader(), length.or(self.size));
        self.verify(body, progress)
    }

    fn verify(
        &self,
        (mut reader, total): (impl Read, Option<u64>),
        mut progress: impl FnMut(Transfer),
    ) -> Result<Verified> {
        ensure!(total.is_none_or(|size| (1..=MAX_PACKAGE).contains(&size)));
        let mut file = tempfile::tempfile()?;
        let mut verifier = self.key.verify_stream(&self.signature)?;
        let mut received = 0u64;
        let mut buffer = vec![0; 65_536];
        loop {
            let count = reader.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            received = received.saturating_add(u64::try_from(count)?);
            ensure!(received <= total.unwrap_or(MAX_PACKAGE));
            let chunk = buffer.get(..count).context("Неверная длина блока")?;
            verifier.update(chunk);
            file.write_all(chunk)?;
            progress(Transfer { received, total });
        }
        ensure!(received > 0 && total.is_none_or(|size| received == size));
        verifier.finalize()?;
        // Только после проверки глобальной подписи можно доверять номеру версии.
        let version = self
            .signature
            .trusted_comment()
            .rsplit('\t')
            .next()
            .and_then(|field| field.strip_prefix("version:"))
            .context("Подпись не содержит версию")?;
        ensure!(Version::parse(version)? == self.version);
        file.rewind()?;
        Ok(Verified(file, self.version.clone()))
    }
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    url: Url,
    signature: String,
    #[serde(default, alias = "size_bytes")]
    size: Option<u64>,
}

pub(super) struct Client {
    endpoint: Url,
    key: PublicKey,
}

#[derive(Clone)]
pub(super) struct Release {
    pub(super) version: Version,
    pub(super) size: Option<u64>,
    url: Url,
    key: PublicKey,
    signature: Signature,
}

fn decoded(text: &str) -> Result<String> {
    Ok(String::from_utf8(STANDARD.decode(text.trim())?)?)
}

fn agent(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into()
}

fn secure(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

impl Client {
    pub(super) fn configured() -> Option<Self> {
        if !cfg!(target_os = "macos") || cfg!(test) {
            return None;
        }
        let endpoint = option_env!("CODEVIEW_UPDATE_ENDPOINT")?;
        let key = option_env!("CODEVIEW_UPDATE_PUBLIC_KEY")?;
        Self::new(endpoint, key).ok()
    }

    fn new(template: &str, public: &str) -> Result<Self> {
        ensure!(template.ends_with("/{{target}}/{{arch}}/{{current_version}}"));
        let address = template
            .replace("{{target}}", "darwin")
            .replace("{{arch}}", std::env::consts::ARCH)
            .replace("{{current_version}}", CURRENT);
        let endpoint = Url::parse(&address)?;
        ensure!(secure(&endpoint) && endpoint.query().is_none());
        let key = PublicKey::decode(&decoded(public)?)?;
        Ok(Self { endpoint, key })
    }

    pub(super) fn check(&self) -> Result<Option<Release>> {
        let mut response = agent(15)
            .get(self.endpoint.as_str())
            .header("Accept", "application/json")
            .call()?;
        if response.status() == 204 {
            return Ok(None);
        }
        ensure!(response.status() == 200);
        let json = response
            .body_mut()
            .with_config()
            .limit(65_536)
            .read_to_vec()?;
        self.parse(&json)
    }

    fn parse(&self, bytes: &[u8]) -> Result<Option<Release>> {
        let manifest: Manifest = serde_json::from_slice(bytes)?;
        let version = Version::parse(
            manifest
                .version
                .strip_prefix('v')
                .unwrap_or(&manifest.version),
        )?;
        if !version.cmp_precedence(&Version::parse(CURRENT)?).is_gt() {
            return Ok(None);
        }
        ensure!(secure(&manifest.url) && manifest.url.origin() == self.endpoint.origin());
        let size = manifest.size.filter(|size| *size > 0);
        ensure!(size.is_none_or(|size| size <= MAX_PACKAGE));
        let signature = Signature::decode(&decoded(&manifest.signature)?)?;
        Ok(Some(Release {
            version,
            size,
            url: manifest.url,
            key: self.key.clone(),
            signature,
        }))
    }
}
