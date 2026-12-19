use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::PersistenceError;

/// Настройки приложения для всех рабочих областей.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AppPreferences {
    /// Запускать локальный сервер MCP при открытии приложения.
    #[serde(default)]
    pub mcp_enabled: bool,
    /// Порт MCP. При первом запуске система выбирает свободный порт вместо нуля.
    #[serde(default)]
    pub mcp_port: u16,
    /// Ширина левой панели в логических пикселях после перетаскивания.
    #[serde(default)]
    pub navigation_width: Option<u16>,
    /// Ширина правой панели в логических пикселях после перетаскивания.
    #[serde(default)]
    pub notes_width: Option<u16>,
    /// Оформление интерфейса и кода.
    pub appearance: Appearance,
    /// Сочетания GPUI по стабильному идентификатору команды. Пустая строка отключает сочетание.
    pub shortcuts: BTreeMap<String, String>,
    /// Явный выбор пользователя. По умолчанию проверяем при запуске настроенной сборки.
    #[serde(default)]
    pub automatic_updates: Option<bool>,
    /// Время последнего успешного ответа сервера в секундах Unix.
    #[serde(default)]
    pub updates_checked_at: Option<i64>,
}

/// Оформление, которое можно сбросить независимо от сочетаний клавиш.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Appearance {
    /// Включает светлую тему.
    pub light: bool,
    /// Семейство шрифта интерфейса или `None` для стандартного шрифта.
    pub interface_font: Option<String>,
    /// Семейство шрифта кода или `None` для стандартного шрифта.
    pub code_font: Option<String>,
    /// Положительный размер текста.
    pub text_size: u16,
    /// Предельный размер отрисованного текста кода в логических пикселях.
    #[serde(default = "default_maximum_code_text_size")]
    pub maximum_code_text_size: u16,
    /// Включает компактное расположение элементов.
    pub compact: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            light: false,
            interface_font: None,
            code_font: None,
            text_size: 14,
            maximum_code_text_size: default_maximum_code_text_size(),
            compact: true,
        }
    }
}

impl AppPreferences {
    pub(crate) fn validate(&self) -> Result<(), PersistenceError> {
        let appearance = &self.appearance;
        if appearance.text_size == 0 {
            return Err(PersistenceError::InvalidPreferences("text_size"));
        }
        if appearance.maximum_code_text_size == 0 {
            return Err(PersistenceError::InvalidPreferences(
                "maximum_code_text_size",
            ));
        }
        for (field, font) in [
            ("interface_font", &appearance.interface_font),
            ("code_font", &appearance.code_font),
        ] {
            if font.as_deref().is_some_and(invalid_text) {
                return Err(PersistenceError::InvalidPreferences(field));
            }
        }
        for (id, shortcut) in &self.shortcuts {
            if invalid_text(id) || (!shortcut.is_empty() && invalid_text(shortcut)) {
                return Err(PersistenceError::InvalidPreferences("shortcuts"));
            }
        }
        Ok(())
    }
}

const fn default_maximum_code_text_size() -> u16 {
    48
}

fn invalid_text(value: &str) -> bool {
    value.is_empty() || value.trim() != value || value.chars().any(char::is_control)
}
