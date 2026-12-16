use codeview_graph::NodeId;
use codeview_model::{FileId, Location};
use gpui_kit::{App, component::ActiveTheme as _, font, px};

use crate::{CanvasRect, CanvasView, CodeCard};

#[derive(Clone, Copy, Debug)]
enum NoteTarget<'a> {
    /// Строка, содержащая начало диапазона.
    Line(&'a Location),
    /// Диапазон объявления символа.
    Symbol(&'a Location),
}

impl CanvasView {
    /// Возвращает карточку или блок файла без изменения состояния canvas.
    pub fn note_file_anchor(&self, file: &FileId) -> Option<CanvasRect> {
        let rect = self.scene.as_ref()?.node(&NodeId::File(file.clone()))?;
        Some(CanvasRect::from_layout(rect, self.state.camera()))
    }

    /// Возвращает строку с началом диапазона без изменения состояния canvas.
    pub fn note_line_anchor(&self, location: &Location) -> Option<CanvasRect> {
        project(
            self.code_card(location.file())?,
            NoteTarget::Line(location),
            0.,
        )
    }

    /// Возвращает диапазон объявления без изменения состояния canvas.
    pub fn note_symbol_anchor(&self, location: &Location, cx: &App) -> Option<CanvasRect> {
        let card = self.code_card(location.file())?;
        let font = font(cx.theme().mono_font_family.clone());
        let size = px(f32::from(cx.theme().mono_font_size) * self.state.camera().zoom());
        let column = crate::canvas::card_source::glyph_width(cx.text_system(), (&font, size), ' ');
        project(card, NoteTarget::Symbol(location), f32::from(column))
    }
}

fn project(card: CodeCard<'_>, target: NoteTarget<'_>, column: f32) -> Option<CanvasRect> {
    match target {
        NoteTarget::Line(location) => card.at(location.range().start()),
        NoteTarget::Symbol(location) => card.token(location.range(), column),
    }
}

#[cfg(test)]
mod tests {
    use codeview_model::{ByteOffset, Location, TextRange};

    use super::{NoteTarget, project};
    use crate::{CanvasPoint, CanvasRect, CodeCard, SourceExcerpt};

    fn location(source: &str, file: &codeview_model::FileId, fragment: &str) -> Location {
        let start = source.find(fragment).expect("фрагмент исходника");
        let offset = |value| ByteOffset::new(u32::try_from(value).expect("смещение примера"));
        let end = start
            .checked_add(fragment.len())
            .expect("конец найденного фрагмента");
        let range = TextRange::new(offset(start), offset(end)).expect("диапазон объявления");
        Location::new(file.clone(), range)
    }

    #[test]
    fn symbol_anchor_covers_declaration_and_line_anchor_covers_its_row() {
        let source = SourceExcerpt::new("fn main() {}\n");
        let file = codeview_model::FileId::new(
            codeview_model::RootId::new(),
            "src/main.rs".parse().expect("путь примера"),
        );
        let location = location("fn main() {}", &file, "main");
        let card = CodeCard::new(
            &source,
            CanvasRect::new(CanvasPoint::new(40., 80.), 600., 200.),
            1.,
        );

        let symbol =
            project(card, NoteTarget::Symbol(&location), 8.).expect("объявление на карточке");
        let line = project(card, NoteTarget::Line(&location), 8.).expect("строка на карточке");

        assert_eq!(symbol.width(), 32.);
        assert_eq!(line.width(), 600.);
        assert_eq!(symbol.origin().y(), line.origin().y());
        assert!(symbol.origin().x() > line.origin().x());
    }

    #[test]
    fn unavailable_target_has_no_anchor() {
        let source = SourceExcerpt::new("fn main() {}\n");
        let file = codeview_model::FileId::new(
            codeview_model::RootId::new(),
            "src/main.rs".parse().expect("путь примера"),
        );
        let location = Location::new(
            file,
            TextRange::new(ByteOffset::new(500), ByteOffset::new(504))
                .expect("диапазон за исходником"),
        );
        let card = CodeCard::new(
            &source,
            CanvasRect::new(CanvasPoint::new(40., 80.), 600., 200.),
            1.,
        );

        let anchor = project(card, NoteTarget::Symbol(&location), 8.);

        assert_eq!(anchor, None);
    }
}
