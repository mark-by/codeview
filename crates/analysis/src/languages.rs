mod csharp;
mod html;
mod python;
pub(super) mod rust;
mod url;

use codeview_model::DependencyKind;
use tree_sitter::Node;

use super::{
    ExtractionError, Language, SymbolKind,
    extract::RawDependency,
    syntax::{node_range, quoted_text},
};

#[derive(Clone, Copy)]
struct QuotedImport {
    node_kind: &'static str,
    field: &'static str,
}

const GO_IMPORT: QuotedImport = QuotedImport {
    node_kind: "import_spec",
    field: "path",
};
const ECMASCRIPT_IMPORT: QuotedImport = QuotedImport {
    node_kind: "import_statement",
    field: "source",
};

pub(super) fn dependencies(
    language: Language,
    node: Node<'_>,
    source: &str,
) -> Result<Option<Vec<RawDependency>>, ExtractionError> {
    match language {
        Language::CSharp => csharp::dependencies(node, source),
        Language::Rust => rust::dependencies(node, source),
        Language::Python => python::dependencies(node, source),
        Language::Go => quoted_dependencies(GO_IMPORT, node, source),
        Language::Markdown | Language::Shell | Language::EcmaConfig => Ok(None),
        Language::Html => html::dependencies(node, source),
        Language::TypeScript | Language::Tsx | Language::JavaScript => {
            if node.kind() == "new_expression" {
                return url::dependency(node, source).map(|value| value.map(|fact| vec![fact]));
            }
            if node.kind() == "export_statement" && node.child_by_field_name("source").is_some() {
                return quoted_dependencies(
                    QuotedImport {
                        node_kind: "export_statement",
                        field: "source",
                    },
                    node,
                    source,
                );
            }
            quoted_dependencies(ECMASCRIPT_IMPORT, node, source)
        }
    }
}

fn quoted_dependencies(
    rule: QuotedImport,
    node: Node<'_>,
    source: &str,
) -> Result<Option<Vec<RawDependency>>, ExtractionError> {
    if node.kind() != rule.node_kind {
        return Ok(None);
    }
    let range = node_range(node)?;
    let literal = node
        .child_by_field_name(rule.field)
        .ok_or(ExtractionError::MalformedDependency { range })?;
    let (specifier, specifier_range) = quoted_text(literal, source)?;
    let dependency = RawDependency::new(specifier, DependencyKind::Import, specifier_range);
    Ok(Some(vec![dependency]))
}

struct SymbolRule {
    language: Language,
    node_kind: &'static str,
    kind: SymbolKind,
}

const SYMBOL_RULES: &[SymbolRule] = &[
    SymbolRule {
        language: Language::CSharp,
        node_kind: "namespace_declaration",
        kind: SymbolKind::Namespace,
    },
    SymbolRule {
        language: Language::CSharp,
        node_kind: "file_scoped_namespace_declaration",
        kind: SymbolKind::Namespace,
    },
    SymbolRule {
        language: Language::CSharp,
        node_kind: "class_declaration",
        kind: SymbolKind::Class,
    },
    SymbolRule {
        language: Language::CSharp,
        node_kind: "struct_declaration",
        kind: SymbolKind::Struct,
    },
    SymbolRule {
        language: Language::CSharp,
        node_kind: "interface_declaration",
        kind: SymbolKind::Interface,
    },
    SymbolRule {
        language: Language::CSharp,
        node_kind: "enum_declaration",
        kind: SymbolKind::Enum,
    },
    SymbolRule {
        language: Language::CSharp,
        node_kind: "method_declaration",
        kind: SymbolKind::Method,
    },
    SymbolRule {
        language: Language::Rust,
        node_kind: "function_item",
        kind: SymbolKind::Function,
    },
    SymbolRule {
        language: Language::Rust,
        node_kind: "struct_item",
        kind: SymbolKind::Struct,
    },
    SymbolRule {
        language: Language::Rust,
        node_kind: "enum_item",
        kind: SymbolKind::Enum,
    },
    SymbolRule {
        language: Language::Rust,
        node_kind: "trait_item",
        kind: SymbolKind::Trait,
    },
    SymbolRule {
        language: Language::Rust,
        node_kind: "mod_item",
        kind: SymbolKind::Module,
    },
    SymbolRule {
        language: Language::Rust,
        node_kind: "type_item",
        kind: SymbolKind::TypeAlias,
    },
    SymbolRule {
        language: Language::Go,
        node_kind: "function_declaration",
        kind: SymbolKind::Function,
    },
    SymbolRule {
        language: Language::Go,
        node_kind: "method_declaration",
        kind: SymbolKind::Method,
    },
    SymbolRule {
        language: Language::Go,
        node_kind: "type_spec",
        kind: SymbolKind::Type,
    },
    SymbolRule {
        language: Language::Go,
        node_kind: "type_alias",
        kind: SymbolKind::Type,
    },
    SymbolRule {
        language: Language::Python,
        node_kind: "function_definition",
        kind: SymbolKind::Function,
    },
    SymbolRule {
        language: Language::Python,
        node_kind: "class_definition",
        kind: SymbolKind::Class,
    },
    SymbolRule {
        language: Language::TypeScript,
        node_kind: "function_declaration",
        kind: SymbolKind::Function,
    },
    SymbolRule {
        language: Language::TypeScript,
        node_kind: "class_declaration",
        kind: SymbolKind::Class,
    },
    SymbolRule {
        language: Language::TypeScript,
        node_kind: "interface_declaration",
        kind: SymbolKind::Interface,
    },
    SymbolRule {
        language: Language::TypeScript,
        node_kind: "type_alias_declaration",
        kind: SymbolKind::TypeAlias,
    },
    SymbolRule {
        language: Language::TypeScript,
        node_kind: "enum_declaration",
        kind: SymbolKind::Enum,
    },
    SymbolRule {
        language: Language::TypeScript,
        node_kind: "method_definition",
        kind: SymbolKind::Method,
    },
    SymbolRule {
        language: Language::JavaScript,
        node_kind: "function_declaration",
        kind: SymbolKind::Function,
    },
    SymbolRule {
        language: Language::JavaScript,
        node_kind: "class_declaration",
        kind: SymbolKind::Class,
    },
    SymbolRule {
        language: Language::JavaScript,
        node_kind: "method_definition",
        kind: SymbolKind::Method,
    },
];

pub(super) fn symbol_kind(language: Language, node_kind: &str) -> Option<SymbolKind> {
    let language = if language == Language::Tsx {
        Language::TypeScript
    } else {
        language
    };
    SYMBOL_RULES
        .iter()
        .find(|rule| rule.language == language && rule.node_kind == node_kind)
        .map(|rule| rule.kind)
}
