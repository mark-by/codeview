use codeview_model::RootId;
use codeview_source::validate_exclusion_patterns;
use serde::{Deserialize, Serialize};

use crate::{PersistenceError, WorkspaceSettings};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>")]
pub(super) struct Exclusions(Vec<String>);

impl TryFrom<Vec<String>> for Exclusions {
    type Error = PersistenceError;

    fn try_from(patterns: Vec<String>) -> Result<Self, Self::Error> {
        validate_exclusion_patterns(&patterns).map_err(PersistenceError::InvalidExclusions)?;
        Ok(Self(patterns))
    }
}

impl WorkspaceSettings {
    /// Учитывать ли `.gitignore` основного проекта.
    pub const fn skip_gitignore(&self) -> bool {
        self.roots.primary.options.respect_gitignore
    }

    /// Меняет только флаг `.gitignore` основного проекта.
    pub const fn set_skip_gitignore(&mut self, enabled: bool) {
        self.roots.primary.options.respect_gitignore = enabled;
    }

    /// Учитывать ли `.gitignore` проекта. Для неизвестного корня возвращает `true`.
    pub fn respect_gitignore(&self, id: RootId) -> bool {
        self.options_for(id)
            .is_none_or(|options| options.respect_gitignore)
    }

    /// Возвращает шаблоны исключений проекта или пустой список для неизвестного корня.
    pub fn excluded_patterns(&self, id: RootId) -> &[String] {
        self.options_for(id)
            .map_or(&[], |options| options.excluded_patterns.0.as_slice())
    }

    /// Заменяет правила индексации одного проекта.
    ///
    /// # Errors
    /// Не меняет настройки, если проект не подключён или шаблоны некорректны.
    pub fn set_indexing(
        &mut self,
        id: RootId,
        (respect, patterns): (bool, Vec<String>),
    ) -> Result<(), PersistenceError> {
        let options = self
            .options_for_mut(id)
            .ok_or(PersistenceError::WorkspaceData("проект не подключён"))?;
        options.excluded_patterns = patterns.try_into()?;
        options.respect_gitignore = respect;
        Ok(())
    }
}
