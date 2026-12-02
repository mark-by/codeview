use codeview_model::{ByteOffset, SymbolId};

/// Выбранный символ и byte offset, с которого начинаются его LSP-запросы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedSymbol {
    id: SymbolId,
    offset: ByteOffset,
}

impl SelectedSymbol {
    /// Связывает стабильную identity символа с позицией в исходном тексте.
    pub const fn new(id: SymbolId, offset: ByteOffset) -> Self {
        Self { id, offset }
    }

    /// Возвращает стабильную identity символа.
    pub const fn id(&self) -> &SymbolId {
        &self.id
    }

    /// Возвращает byte offset для `QueryTarget`.
    pub const fn offset(&self) -> ByteOffset {
        self.offset
    }
}

/// Режим изменения выбора при активации символа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SelectionMode {
    /// Обычный click оставляет только новый символ.
    Replace,
    /// Shift+click добавляет символ к существующему выбору.
    Additive,
}

/// Наблюдаемый результат команды выбора.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SelectionChange {
    /// Прежний выбор заменён одним символом.
    Replaced,
    /// В выбор добавлен новый символ.
    Added,
    /// Символ уже присутствует; additive click ничего не изменил.
    AlreadySelected,
}

/// Упорядоченный набор выбранных символов без дубликатов identity.
#[derive(Debug, Default)]
pub struct SymbolSelection {
    symbols: Vec<SelectedSymbol>,
}

impl SymbolSelection {
    /// Создаёт пустой выбор.
    pub const fn new() -> Self {
        Self {
            symbols: Vec::new(),
        }
    }

    /// Возвращает символы в порядке их добавления.
    pub fn symbols(&self) -> &[SelectedSymbol] {
        &self.symbols
    }

    /// Находит выбранный символ по стабильной identity.
    pub fn get(&self, id: &SymbolId) -> Option<&SelectedSymbol> {
        self.symbols.iter().find(|symbol| symbol.id() == id)
    }

    /// Применяет replacement или additive семантику выбора.
    pub fn select(&mut self, symbol: SelectedSymbol, mode: SelectionMode) -> SelectionChange {
        match mode {
            SelectionMode::Replace => {
                self.symbols.clear();
                self.symbols.push(symbol);
                SelectionChange::Replaced
            }
            SelectionMode::Additive if self.get(symbol.id()).is_some() => {
                SelectionChange::AlreadySelected
            }
            SelectionMode::Additive => {
                self.symbols.push(symbol);
                SelectionChange::Added
            }
        }
    }

    /// Удаляет символ и сообщает, был ли он выбран.
    pub fn remove(&mut self, id: &SymbolId) -> bool {
        if let Some(index) = self.symbols.iter().position(|symbol| symbol.id() == id) {
            self.symbols.remove(index);
            true
        } else {
            false
        }
    }

    /// Очищает выбор, не затрагивая другие состояния приложения.
    pub fn clear(&mut self) {
        self.symbols.clear();
    }
}
