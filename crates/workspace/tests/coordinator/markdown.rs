use std::collections::BTreeMap;

use codeview_model::DependencyKind;

use super::{DependencyTarget, Fixture, TestError, TestExpect, settled};

#[tokio::test]
async fn markdown_graph_counts_local_links_and_images_but_not_code_or_external_urls()
-> Result<(), TestError> {
    let fixture = Fixture::new()?;
    fixture.write(
        "guide/start.md",
        br#"[Start](../README.md)
[Again](../README.md#overview)
[Local](settings.json "Settings")
![Diagram](../assets/diagram.svg)

`[Decoy](inline.md)`

```md
[Decoy](fenced.md)
```

<!-- [Decoy](comment.md) -->

[External](https://example.test/guide/external.md)
[External](//example.test/guide/external.md)
[Missing](missing.md)
[Above root](../../README.md)
[Anchor](#here)
[Loop](start.md)

guide/plain.md
"#,
    )?;
    for (path, content) in [
        ("README.md", b"# Overview".as_slice()),
        ("guide/settings.json", b"{}"),
        ("assets/diagram.svg", b"<svg/>"),
        ("guide/inline.md", b"# Inline"),
        ("guide/fenced.md", b"# Fenced"),
        ("guide/comment.md", b"# Comment"),
        ("guide/external.md", b"# External"),
        ("guide/plain.md", b"# Plain"),
    ] {
        fixture.write(path, content)?;
    }

    let coordinator = fixture.open().await?;
    let snapshot = settled(&coordinator).await?;
    let file = Fixture::file(&snapshot, "guide/start.md")?;
    let records = snapshot
        .graph()
        .files()
        .get(&file)
        .test_expect("Markdown file")?;
    let mut resolved = BTreeMap::new();
    for record in records.edges().values() {
        if let DependencyTarget::Resolved(target) = record.target() {
            assert_eq!(record.kind(), DependencyKind::Reference);
            *resolved.entry(target.path().as_str()).or_insert(0) += 1;
        }
    }
    assert_eq!(
        resolved,
        BTreeMap::from([
            ("README.md", 2),
            ("assets/diagram.svg", 1),
            ("guide/settings.json", 1),
        ])
    );
    coordinator
        .shutdown()
        .await
        .test_expect("workspace shutdown")?;
    Ok(())
}
