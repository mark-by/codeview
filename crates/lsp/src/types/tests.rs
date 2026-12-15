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

#[test]
fn mixed_imports_use_the_document_language_not_the_selected_module() {
    let server = Language::TypeScript;
    assert_eq!(server.document_id("tests/view.jsx"), "javascriptreact");
    assert_eq!(server.document_id("scripts/build.cjs"), "javascript");
    assert_eq!(server.document_id("scripts/build.mjs"), "javascript");

    let server = Language::JavaScript;
    assert_eq!(server.document_id("src/App.tsx"), "typescriptreact");
    assert_eq!(server.document_id("src/app.ts"), "typescript");
    assert_eq!(server.document_id("src/lib.js"), "javascript");
}
