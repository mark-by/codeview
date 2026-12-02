//! Реальная навигация Python через локальный Pyright.

#[path = "real/support.rs"]
pub mod support;

use codeview_lsp::Language;
use support::{Fixture, NavigationCase, Site, TestResult};

#[tokio::test]
#[ignore = "requires pyright-langserver on PATH or CODEVIEW_PYRIGHT_LANGSERVER"]
async fn python_resolves_imported_function_without_changing_workspace() -> TestResult {
    let fixture = Fixture::new(
        Language::Python,
        "CODEVIEW_PYRIGHT_LANGSERVER",
        &[
            (
                "helpers.py",
                "def normalize(value: str) -> str:\n    return value.strip()\n",
            ),
            (
                "main.py",
                "import helpers\n\ndef run() -> str:\n    return helpers.normalize(' x ')\n",
            ),
        ],
    )
    .await?;
    fixture
        .check_navigation(&NavigationCase {
            call: Site {
                path: "main.py",
                symbol: "normalize",
            },
            definition: Site {
                path: "helpers.py",
                symbol: "normalize",
            },
            caller: Site {
                path: "main.py",
                symbol: "run",
            },
        })
        .await
}
