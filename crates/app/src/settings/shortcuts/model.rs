#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ShortcutRow {
    id: String,
    title: String,
    binding: Option<String>,
}

impl ShortcutRow {
    pub(super) fn new(id: &str, title: &str, binding: Option<&str>) -> Self {
        Self {
            id: id.to_owned(),
            title: title.to_owned(),
            binding: binding.map(str::to_owned),
        }
    }

    pub(super) fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn title(&self) -> &str {
        &self.title
    }

    pub(super) fn binding(&self) -> Option<&str> {
        self.binding.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ShortcutChange {
    command_id: String,
    binding: Option<String>,
}

impl ShortcutChange {
    pub(super) fn command_id(&self) -> &str {
        &self.command_id
    }

    pub(super) fn binding(&self) -> Option<&str> {
        self.binding.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ShortcutConflict {
    occupant_title: String,
    target_title: String,
    binding: String,
}

impl ShortcutConflict {
    pub(super) fn occupant_title(&self) -> &str {
        &self.occupant_title
    }

    pub(super) fn target_title(&self) -> &str {
        &self.target_title
    }

    pub(super) fn binding(&self) -> &str {
        &self.binding
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Proposal {
    command_id: String,
    binding: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Capture {
    Recording {
        command_id: String,
    },
    Conflict {
        proposal: Proposal,
        conflict: ShortcutConflict,
    },
}

pub(super) enum RecordOutcome {
    Apply(Vec<ShortcutChange>),
    Conflict,
    Ignored,
}

pub(super) struct EditorModel {
    rows: Vec<ShortcutRow>,
    query: String,
    selected_id: Option<String>,
    capture: Option<Capture>,
}

impl EditorModel {
    pub(super) fn new(rows: Vec<ShortcutRow>) -> Self {
        let selected_id = rows.first().map(|row| row.id.clone());
        Self {
            rows,
            query: String::new(),
            selected_id,
            capture: None,
        }
    }

    pub(super) fn selected_id(&self) -> Option<&str> {
        self.selected_id.as_deref()
    }

    pub(super) const fn is_capturing(&self) -> bool {
        self.capture.is_some()
    }

    pub(super) fn recording_title(&self) -> Option<&str> {
        let Some(Capture::Recording { command_id }) = &self.capture else {
            return None;
        };
        self.row(command_id).map(ShortcutRow::title)
    }

    pub(super) const fn conflict(&self) -> Option<&ShortcutConflict> {
        match &self.capture {
            Some(Capture::Conflict { conflict, .. }) => Some(conflict),
            _ => None,
        }
    }

    pub(super) fn set_query(&mut self, query: String) {
        self.query = query;
        let selected_is_visible = self
            .selected_id
            .as_deref()
            .is_some_and(|id| self.visible_rows().iter().any(|row| row.id == id));
        if !selected_is_visible {
            self.selected_id = self.visible_rows().first().map(|row| row.id.clone());
        }
    }

    pub(super) fn visible_rows(&self) -> Vec<&ShortcutRow> {
        let query = self.query.trim().to_lowercase();
        self.rows
            .iter()
            .filter(|row| query.is_empty() || row.title.to_lowercase().contains(&query))
            .collect()
    }

    pub(super) fn select(&mut self, command_id: &str) {
        if self.row(command_id).is_some() {
            self.selected_id = Some(command_id.to_owned());
        }
    }

    pub(super) fn start_recording(&mut self) {
        if let Some(command_id) = self.selected_id.clone() {
            self.capture = Some(Capture::Recording { command_id });
        }
    }

    pub(super) fn record(&mut self, binding: Option<String>) -> RecordOutcome {
        let Some(Capture::Recording { command_id }) = &self.capture else {
            return RecordOutcome::Ignored;
        };
        let command_id = command_id.clone();
        let Some(target) = self.row(&command_id) else {
            return RecordOutcome::Ignored;
        };
        let conflict = binding.as_ref().and_then(|binding| {
            self.rows
                .iter()
                .find(|row| row.id != command_id && row.binding.as_ref() == Some(binding))
        });
        let proposal = Proposal {
            command_id: command_id.clone(),
            binding: binding.clone(),
        };
        if let Some(occupant) = conflict {
            let conflict = ShortcutConflict {
                occupant_title: occupant.title.clone(),
                target_title: target.title.clone(),
                binding: binding.unwrap_or_default(),
            };
            self.capture = Some(Capture::Conflict {
                proposal,
                conflict: conflict.clone(),
            });
            return RecordOutcome::Conflict;
        }
        self.capture = None;
        RecordOutcome::Apply(vec![ShortcutChange {
            command_id,
            binding,
        }])
    }

    pub(super) fn confirm_conflict(&mut self) -> Vec<ShortcutChange> {
        let Some(Capture::Conflict { proposal, .. }) = self.capture.take() else {
            return Vec::new();
        };
        let mut changes: Vec<_> = self
            .rows
            .iter()
            .filter(|row| {
                row.id() != proposal.command_id && row.binding() == proposal.binding.as_deref()
            })
            .map(|row| ShortcutChange {
                command_id: row.id.clone(),
                binding: None,
            })
            .collect();
        changes.push(ShortcutChange {
            command_id: proposal.command_id,
            binding: proposal.binding,
        });
        changes
    }

    pub(super) fn cancel_capture(&mut self) {
        self.capture = None;
    }

    pub(super) fn replace_rows(&mut self, rows: Vec<ShortcutRow>) {
        self.rows = rows;
        self.capture = None;
        if self
            .selected_id
            .as_ref()
            .is_none_or(|id| self.row(id).is_none())
        {
            self.selected_id = self.rows.first().map(|row| row.id.clone());
        }
    }

    fn row(&self, command_id: &str) -> Option<&ShortcutRow> {
        self.rows.iter().find(|row| row.id == command_id)
    }
}

#[cfg(test)]
mod tests {
    use super::{EditorModel, RecordOutcome, ShortcutRow};

    fn rows() -> Vec<ShortcutRow> {
        vec![
            ShortcutRow::new("workspace.quick_open", "Go to file", Some("cmd-p")),
            ShortcutRow::new("workspace.search", "Search in code", Some("cmd-shift-f")),
            ShortcutRow::new("workspace.palette", "Command palette", Some("cmd-k")),
        ]
    }

    fn visible_rows(editor: &EditorModel) -> Vec<ShortcutRow> {
        editor.visible_rows().into_iter().cloned().collect()
    }

    #[test]
    fn search_filters_by_case_insensitive_command_title() {
        // Arrange: редактор содержит команды с разными названиями.
        let mut editor = EditorModel::new(rows());

        // Act: пользователь ищет фрагмент названия другим регистром.
        editor.set_query("SEARCH".to_owned());

        // Assert: остаётся только команда, название которой содержит запрос.
        let visible = editor.visible_rows();
        assert_eq!(visible.len(), 1);
        assert_eq!(
            visible.first().map(|row| row.id()),
            Some("workspace.search")
        );
        assert_eq!(editor.selected_id(), Some("workspace.search"));
    }

    #[test]
    fn recording_without_conflict_returns_change_for_selected_command() {
        // Arrange: пользователь выбрал команду и начал запись.
        let mut editor = EditorModel::new(rows());
        editor.select("workspace.palette");
        editor.start_recording();

        // Act: пользователь нажал свободное сочетание.
        let outcome = editor.record(Some("cmd-alt-p".to_owned()));

        // Assert: редактор возвращает одно изменение и завершает запись.
        let RecordOutcome::Apply(changes) = outcome else {
            panic!("свободное сочетание должно применяться без подтверждения");
        };
        assert_eq!(changes.len(), 1);
        let change = changes.first().expect("одно изменение привязки");
        assert_eq!(change.command_id(), "workspace.palette");
        assert_eq!(change.binding(), Some("cmd-alt-p"));
        assert!(!editor.is_capturing());
    }

    #[test]
    fn conflict_requires_confirmation_and_cancel_preserves_both_bindings() {
        // Arrange: новое сочетание уже принадлежит другой команде.
        let mut editor = EditorModel::new(rows());
        editor.select("workspace.palette");
        editor.start_recording();

        // Act: пользователь ввёл занятое сочетание, затем отменил замену.
        let outcome = editor.record(Some("cmd-p".to_owned()));
        let RecordOutcome::Conflict = outcome else {
            panic!("занятое сочетание должно требовать подтверждения");
        };
        assert_eq!(
            editor.conflict().map(|conflict| conflict.occupant_title()),
            Some("Go to file")
        );
        editor.cancel_capture();

        // Assert: исходные привязки обеих команд не изменились.
        assert_eq!(visible_rows(&editor), rows());
        assert!(!editor.is_capturing());
    }

    #[test]
    fn confirming_conflict_replaces_target_and_disables_previous_occupant() {
        // Arrange: редактор показывает конфликт между двумя командами.
        let mut editor = EditorModel::new(rows());
        editor.select("workspace.palette");
        editor.start_recording();
        let _ = editor.record(Some("cmd-p".to_owned()));

        // Act: пользователь явно подтвердил замену.
        let changes = editor.confirm_conflict();

        // Assert: цель получила клавиши, прежний владелец стал отключённым.
        assert_eq!(changes.len(), 2);
        let occupant = changes.first().expect("отключение прежнего владельца");
        let target = changes.get(1).expect("назначение выбранной команде");
        assert_eq!(occupant.command_id(), "workspace.quick_open");
        assert_eq!(occupant.binding(), None);
        assert_eq!(target.command_id(), "workspace.palette");
        assert_eq!(target.binding(), Some("cmd-p"));
        assert!(!editor.is_capturing());
    }

    #[test]
    fn escape_during_recording_discards_unsaved_input() {
        // Arrange: пользователь начал менять привязку команды.
        let mut editor = EditorModel::new(rows());
        editor.select("workspace.quick_open");
        editor.start_recording();

        // Act: пользователь отменил запись до ввода нового сочетания.
        editor.cancel_capture();

        // Assert: сохранённые строки остались прежними, запись завершена.
        assert_eq!(visible_rows(&editor), rows());
        assert!(!editor.is_capturing());
    }

    #[test]
    fn restoring_defaults_replaces_only_shortcut_rows() {
        // Arrange: пользователь менял выбор и начал запись.
        let mut editor = EditorModel::new(rows());
        editor.select("workspace.palette");
        editor.start_recording();
        let defaults = vec![ShortcutRow::new(
            "workspace.palette",
            "Command palette",
            Some("cmd-shift-p"),
        )];

        // Act: владелец вернул стандартные строки после очистки preferences.shortcuts.
        editor.replace_rows(defaults.clone());

        // Assert: редактор показывает стандартные привязки и выходит из записи.
        assert_eq!(visible_rows(&editor), defaults);
        assert_eq!(editor.selected_id(), Some("workspace.palette"));
        assert!(!editor.is_capturing());
    }
}
