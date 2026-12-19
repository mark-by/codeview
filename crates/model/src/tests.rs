use crate::{
    ByteOffset, DependencyKind, DependencyRecord, DependencyTarget, DocumentRevision,
    ExternalLocation, FileId, GraphRevision, Location, RelativePath, RelativePathError, RootId,
    RootRevision, SourceLocation, SymbolId, TextRange,
};
use url::Url;

fn file(root: RootId, path: &str) -> FileId {
    FileId::new(root, RelativePath::new(path).unwrap())
}

#[test]
fn file_id_normalizes_portable_relative_path() {
    let root = RootId::new();
    let id = file(root, "./src//nested\\main.rs");

    assert_eq!(id.root(), root);
    assert_eq!(id.path().as_str(), "src/nested/main.rs");
}

#[test]
fn cloned_file_ids_share_normalized_path_storage() {
    let id = file(RootId::new(), "src/./nested/main.rs");

    let copy = id.clone();

    assert!(std::ptr::eq(id.path().as_str(), copy.path().as_str()));
    assert_eq!(String::from(copy.path().clone()), "src/nested/main.rs");
}

#[test]
fn relative_path_rejects_absolute_and_parent_paths() {
    assert_eq!(
        RelativePath::new("/tmp/main.rs"),
        Err(RelativePathError::Absolute)
    );
    assert_eq!(
        RelativePath::new("src/../main.rs"),
        Err(RelativePathError::ParentDirectory)
    );
}

#[test]
fn document_revision_depends_only_on_content() {
    let first = DocumentRevision::from_content(b"fn main() {}\n");
    let same = DocumentRevision::from_content(b"fn main() {}\n");
    let changed = DocumentRevision::from_content(b"fn main() { println!(); }\n");

    assert_eq!(first, same);
    assert_ne!(first, changed);
}

#[test]
fn monotonic_revisions_report_overflow() {
    assert_eq!(
        RootRevision::INITIAL.checked_next(),
        Some(RootRevision::new(1))
    );
    assert_eq!(GraphRevision::new(u64::MAX).checked_next(), None);
}

#[test]
fn text_range_rejects_reversed_offsets() {
    let result = TextRange::new(ByteOffset::new(9), ByteOffset::new(3));

    assert!(result.is_err());
}

#[test]
fn dependency_record_changes_target_without_changing_identity_inputs() {
    let root = RootId::new();
    let source = file(root, "src/main.rs");
    let target = file(root, "src/module.rs");
    let range = TextRange::new(ByteOffset::new(0), ByteOffset::new(12)).unwrap();
    let unresolved = DependencyRecord::new(source.clone(), "crate::module".to_owned(), range)
        .with_kind(DependencyKind::Module);
    let resolved = unresolved
        .clone()
        .with_target(DependencyTarget::Resolved(target.clone()));

    assert_eq!(unresolved.target(), &DependencyTarget::Unresolved);
    assert_eq!(resolved.target(), &DependencyTarget::Resolved(target));
    assert_eq!(resolved.source(), &source);
    assert_eq!(resolved.specifier(), "crate::module");
}

#[test]
fn external_location_is_not_a_workspace_location() {
    let range = TextRange::new(ByteOffset::new(4), ByteOffset::new(8)).unwrap();
    let url = Url::parse("file:///usr/local/lib/example.rs").unwrap();
    let revision = DocumentRevision::from_content(b"pub fn example() {}");
    let location = SourceLocation::External(ExternalLocation::new(url.clone(), range, revision));
    let serialized = serde_json::to_string(&location).unwrap();
    let restored: SourceLocation = serde_json::from_str(&serialized).unwrap();

    let external = restored
        .workspace()
        .expect_err("внешний URI получил FileId");
    assert_eq!(external.url(), &url);
    assert_eq!(external.range(), range);
    assert_eq!(external.revision(), revision);
}

#[test]
fn symbol_id_requires_a_stable_nonempty_path() {
    let root = RootId::new();
    let source = file(root, "src/main.rs");

    assert!(SymbolId::new(source.clone(), Vec::new()).is_err());
    let symbol = SymbolId::new(source, vec!["main".to_owned()]).unwrap();
    assert_eq!(symbol.path(), &["main".to_owned()]);
}

#[test]
fn workspace_location_preserves_file_and_range() {
    let root = RootId::new();
    let source = file(root, "src/main.rs");
    let range = TextRange::new(ByteOffset::new(2), ByteOffset::new(6)).unwrap();
    let location = Location::new(source.clone(), range);

    assert_eq!(location.file(), &source);
    assert_eq!(location.range(), range);
}

#[test]
fn text_range_deserialization_rejects_reversed_offsets() {
    let value = serde_json::json!({"start": 9, "end": 3});

    assert!(serde_json::from_value::<TextRange>(value).is_err());
}

#[test]
fn symbol_id_deserialization_rejects_empty_path() {
    let source = file(RootId::new(), "src/main.rs");
    let symbol = SymbolId::new(source, vec!["main".to_owned()]).unwrap();
    let mut value = serde_json::to_value(symbol).unwrap();
    value
        .as_object_mut()
        .unwrap()
        .insert("path".to_owned(), serde_json::json!([]));

    assert!(serde_json::from_value::<SymbolId>(value).is_err());
}

#[test]
fn byte_offset_returns_the_wrapped_value() {
    assert_eq!(ByteOffset::new(7).get(), 7);
}

#[test]
fn document_revision_exposes_its_content_hash() {
    let content = b"fn main() {}\n";
    let revision = DocumentRevision::from_content(content);

    assert_eq!(
        revision.content_hash().as_bytes(),
        blake3::hash(content).as_bytes()
    );
}
