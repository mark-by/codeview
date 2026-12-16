use codeview_canvas::SourceExcerpt;
use codeview_lsp::ServerState;
use codeview_model::{ByteOffset, FileId, TextRange};
use codeview_symbols::AnswerState;
use gpui_kit::{App, Context};

use super::{CodeView, NavigationSection, contextual::Operation};
use crate::app::{
    lsp_workspace::language_for,
    symbol_targets::{SymbolTarget, line_tokens},
    symbols::query_kinds,
};

impl CodeView {
    pub(super) fn resolve_symbol(
        &self,
        (file, offset): (&FileId, ByteOffset),
        cx: &App,
    ) -> Option<SymbolTarget> {
        let document = self.documents.get(file)?;
        let card = self.canvas.read(cx).code_card(file)?;
        symbol_at((file, document), card.source(), offset)
    }

    pub(super) fn symbol_reason(
        &self,
        position: (&FileId, ByteOffset),
        (operation, cx): (Operation, &App),
    ) -> Option<&'static str> {
        if operation == Operation::NoteSymbol {
            return self
                .resolve_symbol(position, cx)
                .is_none()
                .then_some("Symbol no longer available");
        }
        let Operation::Symbol(kind) = operation else {
            return Some("Select a symbol");
        };
        let Some(target) = self.resolve_symbol(position, cx) else {
            return Some("Symbol no longer available");
        };
        if !query_kinds(target.class()).contains(&kind) {
            return Some("Not applicable to this symbol");
        }
        let answer = self
            .symbols
            .state()
            .overlay()
            .answers()
            .iter()
            .find(|answer| {
                answer.symbol().id() == target.id()
                    && answer.symbol().offset() == target.offset()
                    && answer.kind() == kind
            });
        if answer.is_some_and(|answer| matches!(answer.state(), AnswerState::Unsupported(_))) {
            return Some("Unsupported by the language server");
        }
        self.language_server_reason(position.0)
    }

    fn language_server_reason(&self, file: &FileId) -> Option<&'static str> {
        if self.history.comparison.is_some() {
            return Some("Return to the working tree for language server queries");
        }
        let Some(language) = language_for(file) else {
            return Some("No language server for this file type");
        };
        if self.lsp_for(file.root()).is_none() {
            return Some("Language server unavailable");
        }
        match self
            .servers_for(file.root())
            .and_then(|servers| servers.get(&language))
        {
            Some(ServerState::NotInstalled) => Some("Language server not installed"),
            Some(ServerState::Failed { .. }) => Some("Language server failed"),
            _ => self.selection_server_error((file.root(), language)),
        }
    }

    pub(super) fn execute_symbol(
        &mut self,
        (file, offset, operation): (&FileId, ByteOffset, Operation),
        cx: &mut Context<'_, Self>,
    ) {
        let (Operation::Symbol(kind), Some(target)) =
            (operation, self.resolve_symbol((file, offset), cx))
        else {
            self.error = Some("Symbol no longer available".into());
            return;
        };
        let selected = self.symbols.state().selection().symbols();
        if !selected
            .iter()
            .any(|symbol| symbol.id() == target.id() && symbol.offset() == offset)
        {
            self.select_symbol((target, false), cx);
        } else if let Some(answer) = self
            .symbols
            .state()
            .overlay()
            .answers()
            .iter()
            .find(|answer| answer.symbol().id() == target.id() && answer.kind() == kind)
        {
            self.symbols.set_answer_enabled(answer.query_id(), true);
        }
        self.symbols.set_kind_enabled(kind, true);
        self.set_navigation(NavigationSection::Symbols, cx);
    }
}

fn symbol_at(
    (file, document): (&FileId, &str),
    source: &SourceExcerpt,
    offset: ByteOffset,
) -> Option<SymbolTarget> {
    if let Some(block) = source.declaration(offset) {
        return SymbolTarget::declaration((file, document), source, block);
    }
    let row = source.reference_row(TextRange::new(offset, offset).ok()?)?;
    let line = source.lines().get(row)?;
    let prefix = document.get(..usize::try_from(offset.get()).ok()?)?;
    let start = prefix
        .rfind('\n')
        .map_or(0, |index| index.saturating_add(1));
    let text = document.get(start..)?.split('\n').next()?;
    line_tokens(file, line, (text, start))
        .into_iter()
        .filter_map(|token| token.target)
        .find(|target| target.offset() == offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::symbols::SymbolClass;
    use codeview_model::RootId;

    #[test]
    fn symbol_command_resolves_the_clicked_call_after_utf8_and_crlf() {
        // Arrange: вторая строка содержит вызов и его аргумент.
        let file = FileId::new(
            RootId::from_uuid(uuid::Uuid::nil()),
            "src/lib.rs".parse().unwrap(),
        );
        let text = "// пример\r\n    run(value);";
        let source = SourceExcerpt::for_path(text, file.path().as_str());
        let offset = ByteOffset::new(u32::try_from(text.find("run").unwrap()).unwrap());

        // Act: разрешаем смещение правого клика.
        let target = symbol_at((&file, text), &source, offset).unwrap();

        // Assert: для вызова доступны входящие и исходящие связи.
        assert_eq!(target.name(), "run");
        assert_eq!(target.class(), SymbolClass::Function);
    }
}
