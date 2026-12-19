use codeview_graph::{FolderId, NodeId};
use codeview_model::{ByteOffset, FileId};
use gpui_kit::{App, EventEmitter, Pixels, Point, Window};

use crate::{CanvasPoint, CanvasView, CodeSide};

/// Объект под указателем при правом клике.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CanvasContextTarget {
    /// Свободная область холста.
    Background,
    /// Папка графа.
    Folder(FolderId),
    /// Файл вне области символа.
    File(FileId),
    /// Токен или объявление, в теле которого нажали кнопку.
    Symbol {
        /// Исходный файл.
        file: FileId,
        /// Начало имени в байтах UTF-8 от начала файла.
        offset: ByteOffset,
    },
    /// Токен в базовом исходнике сравнения.
    BaseSymbol {
        /// Исходный файл базовой версии.
        file: FileId,
        /// Смещение от начала файла базовой версии.
        offset: ByteOffset,
    },
}

/// Запрос контекстного меню после отпускания правой кнопки без переноса.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasContextRequested {
    position: Point<Pixels>,
    target: CanvasContextTarget,
}

impl CanvasContextRequested {
    /// Точка открытия меню в координатах окна.
    pub const fn position(&self) -> Point<Pixels> {
        self.position
    }

    /// Объект команды независимо от текущего выделения.
    pub const fn target(&self) -> &CanvasContextTarget {
        &self.target
    }
}

impl EventEmitter<CanvasContextRequested> for CanvasView {}

impl CanvasView {
    pub(crate) fn context_request(
        &self,
        (point, position): (CanvasPoint, Point<Pixels>),
        (window, cx): (&Window, &App),
    ) -> CanvasContextRequested {
        let hit = self.snapshot().and_then(|frame| frame.hit_test(point));
        let target = match hit.map(NodeId::try_file) {
            None => CanvasContextTarget::Background,
            Some(Err(folder)) => CanvasContextTarget::Folder(folder.clone()),
            Some(Ok(file)) => {
                let offset = self
                    .code_targets
                    .as_ref()
                    .and_then(|targets| targets.offset_at(position))
                    .or_else(|| {
                        self.block_at(point, self.block_metrics(window, cx))
                            .map(|(_, block)| (CodeSide::Current, block.name_range().start()))
                    });
                offset.map_or_else(
                    || CanvasContextTarget::File(file.clone()),
                    |(side, offset)| match side {
                        CodeSide::Current => CanvasContextTarget::Symbol {
                            file: file.clone(),
                            offset,
                        },
                        CodeSide::Base => CanvasContextTarget::BaseSymbol {
                            file: file.clone(),
                            offset,
                        },
                    },
                )
            }
        };
        CanvasContextRequested { position, target }
    }
}
