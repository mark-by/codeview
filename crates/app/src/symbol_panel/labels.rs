use codeview_model::{SourceLocation, SymbolId};
use codeview_search::SearchIndex;
use gpui_kit::SharedString;

use crate::shell::CodeView;

impl CodeView {
    pub(super) fn symbol_label(&self, symbol: &SymbolId) -> String {
        let name = symbol.path().join("::");
        if let Some(index) = self
            .search_index
            .as_ref()
            .filter(|index| index.has_multiple_roots())
        {
            return format!("{name} · {}", index.display_path(symbol.file()));
        }
        name
    }
}

pub(super) fn location_button(
    index: Option<&SearchIndex>,
    prefix: std::fmt::Arguments<'_>,
    location: &SourceLocation,
) -> (SharedString, String) {
    match location {
        SourceLocation::Workspace(location) => {
            let file = location.file();
            let path = file.path().as_str();
            let offset = location.range().start().get();
            let id = if index.is_some_and(SearchIndex::has_multiple_roots) {
                format!("{prefix}:{}:{path}:{offset}", file.root().as_uuid())
            } else {
                format!("{prefix}:{path}:{offset}")
            };
            let path = index.map_or_else(|| path.into(), |index| index.display_path(file));
            let label = match index.and_then(|index| index.line_number(location)) {
                Some(line) => format!("{path}:{}", line.get()),
                None => path.into_owned(),
            };
            (id.into(), label)
        }
        SourceLocation::External(location) => {
            let url = location.url();
            let id = format!("{prefix}:{url}:{}", location.range().start().get());
            (id.into(), url.to_string())
        }
    }
}
