use codeview_canvas::{CodeSide, SourceExcerpt};
use codeview_model::{ByteOffset, FileId, TextRange};
use codeview_symbols::AnswerState;
use gpui_kit::{App, Context};

use super::{CodeView, NavigationSection, contextual::Operation};
use crate::app::{
    symbol_targets::{SymbolTarget, line_tokens},
    symbols::query_kinds,
};

impl CodeView {
    pub(super) fn resolve_symbol(
        &self,
        (file, offset, side): (&FileId, ByteOffset, CodeSide),
        cx: &App,
    ) -> Option<SymbolTarget> {
        let canvas = self.canvas.read(cx);
        let source = match side {
            CodeSide::Current => canvas.code_card(file)?.source(),
            CodeSide::Base => canvas.base_source_excerpt(file)?,
            _ => return None,
        };
        let document = source.document()?;
        if side == CodeSide::Current && self.documents.get(file)? != document {
            return None;
        }
        symbol_at((file, document), source, offset)?.on_side(side)
    }

    pub(super) fn symbol_reason(
        &self,
        position: (&FileId, ByteOffset, CodeSide),
        (operation, cx): (Operation, &App),
    ) -> Option<&'static str> {
        if operation == Operation::NoteSymbol {
            if position.2 == CodeSide::Base {
                return Some("Notes refer to symbols in the working tree");
            }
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
                    && self.current_answer(answer)
            });
        if answer.is_some_and(|answer| matches!(answer.state(), AnswerState::Unsupported(_))) {
            return Some("Unsupported by the language server");
        }
        self.symbol_server_reason((position.0, position.2))
    }

    pub(super) fn execute_symbol(
        &mut self,
        (position, operation): ((&FileId, ByteOffset, CodeSide), Operation),
        cx: &mut Context<'_, Self>,
    ) {
        let (Operation::Symbol(kind), Some(target)) =
            (operation, self.resolve_symbol(position, cx))
        else {
            self.error = Some("Symbol no longer available".into());
            return;
        };
        let selected = self.symbols.state().selection().symbols();
        let id = target.id().clone();
        let query = self
            .symbols
            .state()
            .overlay()
            .answers()
            .iter()
            .find(|answer| {
                answer.symbol().id() == &id
                    && answer.symbol().offset() == target.offset()
                    && answer.kind() == kind
                    && self.current_answer(answer)
            })
            .map(codeview_symbols::SymbolAnswer::query_id);
        if let Some(query) = query {
            self.symbols.set_answer_enabled(query, true);
        } else if !self.symbols.is_pending(&id, kind)
            || !selected
                .iter()
                .any(|symbol| symbol.id() == &id && symbol.offset() == target.offset())
        {
            self.select_symbol((target, false), cx);
        }
        self.symbols.focus_answer(&id, kind);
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
        .find_map(|token| {
            let target = token.target?;
            let start = target.offset().get() as usize;
            (start..start.checked_add(token.text.len())?)
                .contains(&(offset.get() as usize))
                .then_some(target)
        })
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

    #[test]
    fn symbol_command_resolves_a_continuation_byte_to_the_start_of_the_identifier() {
        let file = FileId::new(
            RootId::from_uuid(uuid::Uuid::nil()),
            "src/lib.rs".parse().unwrap(),
        );
        let prefix = format!("// строка\r\n{}", " ".repeat(98));
        let text = format!("{prefix}значение;");
        let source = SourceExcerpt::for_path(&text, file.path().as_str());
        let continuation = ByteOffset::new(u32::try_from(prefix.len() + "зн".len()).unwrap());

        let target = symbol_at((&file, &text), &source, continuation).unwrap();

        assert_eq!(target.name(), "значение");
        assert_eq!(target.offset().get() as usize, prefix.len());
        assert_eq!(target.class(), SymbolClass::Variable);
    }
}
