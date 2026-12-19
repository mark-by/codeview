use codeview_model::{SourceLocation, SymbolId, SymbolSide};
use codeview_search::SearchIndex;
use codeview_symbols::SymbolAnswer;
use gpui_kit::{App, SharedString};

use crate::app::shell::CodeView;

impl CodeView {
    pub(super) fn symbol_label(&self, symbol: &SymbolId) -> String {
        let mut name = symbol.path().join("::");
        if symbol.side() == SymbolSide::Base {
            name.push_str(" · Git base");
        }
        if let Some(index) = self
            .search_index
            .as_ref()
            .filter(|index| index.has_multiple_roots())
        {
            return format!("{name} · {}", index.display_path(symbol.file()));
        }
        name
    }

    pub(super) fn answer_location_button(
        &self,
        (answer, source): (&SymbolAnswer, &SourceLocation),
        (prefix, cx): (std::fmt::Arguments<'_>, &App),
    ) -> (SharedString, String) {
        let index = self.search_index.as_deref();
        if answer.symbol().id().side() == SymbolSide::Base {
            let line = source.workspace().ok().and_then(|location| {
                self.canvas
                    .read(cx)
                    .base_source_excerpt(location.file())?
                    .reference_row(location.range())
                    .map(|row| row.saturating_add(1))
            });
            return location_label(index, prefix, (source, line));
        }
        location_button(index, prefix, source)
    }
}

pub(super) fn location_button(
    index: Option<&SearchIndex>,
    prefix: std::fmt::Arguments<'_>,
    location: &SourceLocation,
) -> (SharedString, String) {
    let line = location
        .workspace()
        .ok()
        .and_then(|location| index?.line_number(location))
        .and_then(|line| usize::try_from(line.get()).ok());
    location_label(index, prefix, (location, line))
}

fn location_label(
    index: Option<&SearchIndex>,
    prefix: std::fmt::Arguments<'_>,
    (location, line): (&SourceLocation, Option<usize>),
) -> (SharedString, String) {
    match location.workspace() {
        Ok(location) => {
            let file = location.file();
            let path = file.path().as_str();
            let offset = location.range().start().get();
            let id = if index.is_some_and(SearchIndex::has_multiple_roots) {
                format!("{prefix}:{}:{path}:{offset}", file.root().as_uuid())
            } else {
                format!("{prefix}:{path}:{offset}")
            };
            let path = index.map_or_else(|| path.into(), |index| index.display_path(file));
            let label = match line {
                Some(line) => format!("{path}:{line}"),
                None => path.into_owned(),
            };
            (id.into(), label)
        }
        Err(location) => {
            let url = location.url();
            let id = format!("{prefix}:{url}:{}", location.range().start().get());
            (id.into(), url.to_string())
        }
    }
}
