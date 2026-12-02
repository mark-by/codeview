use super::*;

#[test]
fn language_ids_match_lsp_document_protocol() {
    for (language, expected) in [
        (Language::CSharp, "csharp"),
        (Language::Rust, "rust"),
        (Language::Go, "go"),
        (Language::Python, "python"),
        (Language::TypeScript, "typescript"),
        (Language::JavaScript, "javascript"),
    ] {
        assert_eq!(language.lsp_id(), expected);
    }
}
