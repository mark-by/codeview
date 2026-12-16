use std::io::Cursor;

use super::*;

// Одноразовый вектор tauri-plugin-updater 2.14.1: пакет «test», версия 2.0.0.
const PUBLIC: &str = "untrusted comment: minisign public key: A49EF4746FA6E6D7\nRWTX5qZvdPSepDGWg2bz8n6ArQnBMwgQK1geVosorcbLzcunD+KJ+cYe";
const SIGNATURE: &str = "untrusted comment: signature from tauri secret key\nRUTX5qZvdPSepPF2zsjvP/L/TQtBLRnWRvaq+4omK1UEugtQp/USrGiI1v762sDy3id3aor7bRC9ETyeot6lMHHrWoZ5hjUM1Qc=\ntrusted comment: timestamp:1791649051\tfile:payload\tversion:2.0.0\nDDq2CLOEl5cQmC2eJRHlnZPVViOZsu1CjpPKQoei4A/XBfkDqGO0B+QMrcrHgEQ5qV3mne75tdFWhJpqUXh9AA==";
const TEMPLATE: &str = "https://updates.example/api/desktop/updates/codeview/stable/{{target}}/{{arch}}/{{current_version}}";
const URL: &str = "https://updates.example/codeview.app.tar.gz";

impl crate::app::updates::Updates {
    pub(crate) fn available_fixture() -> anyhow::Result<Self> {
        let release = release("2.0.0", URL)?.context("ожидалась новая версия")?;
        Ok(Self {
            phase: crate::app::updates::Phase::Available(release),
            open: false,
        })
    }
}

fn release(version: &str, url: &str) -> anyhow::Result<Option<Release>> {
    let client = Client::new(TEMPLATE, &STANDARD.encode(PUBLIC))?;
    let metadata = serde_json::json!({
        "version": version,
        "url": url,
        "signature": STANDARD.encode(SIGNATURE),
        "notes": "Release",
    });
    client.parse(&serde_json::to_vec(&metadata)?)
}

#[test]
fn endpoint_expands_the_desktop_template() -> anyhow::Result<()> {
    let client = Client::new(TEMPLATE, &STANDARD.encode(PUBLIC))?;
    let arch = std::env::consts::ARCH;
    assert_eq!(
        client.endpoint.as_str(),
        format!(
            "https://updates.example/api/desktop/updates/codeview/stable/darwin/{arch}/{CURRENT}"
        )
    );
    assert!(
        Client::new(
            &TEMPLATE.replace("https:", "http:"),
            &STANDARD.encode(PUBLIC)
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn manifest_rejects_foreign_origins_and_ignores_old_releases() -> anyhow::Result<()> {
    assert!(release("2.0.0", "https://updates.example.evil/package").is_err());
    assert!(release("2.0.0", "http://updates.example/package").is_err());
    assert!(release("2.0.0", "https://updates.example:444/package").is_err());
    assert!(release(CURRENT, URL)?.is_none());
    assert!(release("0.0.1", URL)?.is_none());
    Ok(())
}

#[test]
fn valid_signature_does_not_authorize_another_version() -> anyhow::Result<()> {
    let changed = release("2.0.1", URL)?.context("ожидалась новая версия")?;
    assert!(
        changed
            .verify((Cursor::new(b"test"), None), |_| {})
            .is_err()
    );
    Ok(())
}

#[test]
fn interrupted_download_can_retry_without_a_content_length() -> anyhow::Result<()> {
    // Arrange: сервер не указал размер архива в JSON.
    let available = release("v2.0.0", URL)?.context("ожидалась новая версия")?;
    assert!(available.size.is_none());
    assert!(
        available
            .verify((Cursor::new(b"tes"), Some(4)), |_| {})
            .is_err()
    );
    assert!(
        available
            .verify((Cursor::new(b"fake"), Some(4)), |_| {})
            .is_err()
    );

    // Act: повторный запрос вернул полный подписанный пакет без Content-Length.
    let mut progress = Vec::new();
    let mut package = available.verify((Cursor::new(b"test"), None), |p| progress.push(p))?;
    let mut bytes = Vec::new();
    package.0.read_to_end(&mut bytes)?;

    // Assert: для установки доступны только проверенные байты, без вымышленного процента.
    assert_eq!(bytes, b"test");
    assert_eq!(
        progress.last().map(|p| (p.received, p.percent())),
        Some((4, None))
    );
    Ok(())
}
