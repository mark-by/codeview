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
#[serde(try_from = "StoredAppearance")]
pub struct Appearance {
    /// Включает светлую тему.
    pub light: bool,
    /// Семейство шрифта интерфейса или `None` для стандартного шрифта.
    pub interface_font: Option<String>,
    /// Семейство шрифта кода или `None` для стандартного шрифта.
    pub code_font: Option<String>,
    /// Положительный размер текста.
    pub text_size: u16,
    /// Предельный масштаб холста относительно размера шрифта кода.
    #[serde(rename = "maximum_code_zoom_tenths")]
    pub maximum_code_zoom: CodeZoomLimit,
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
            maximum_code_zoom: CodeZoomLimit::MAX,
            compact: true,
        }
    }
}

/// Предельный масштаб холста с точностью до одной десятой.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct CodeZoomLimit(u8);

impl CodeZoomLimit {
    /// Наименьший предельный масштаб.
    pub const MIN: Self = Self(1);
    /// Наибольший предельный масштаб.
    pub const MAX: Self = Self(30);
    /// Шаг изменения предельного масштаба.
    pub const STEP: f32 = 0.1;

    /// Создаёт предел из числа десятых долей масштаба.
    pub const fn from_tenths(tenths: u8) -> Option<Self> {
        if tenths >= Self::MIN.0 && tenths <= Self::MAX.0 {
            Some(Self(tenths))
        } else {
            None
        }
    }

    /// Возвращает максимальный масштаб камеры.
    pub fn factor(self) -> f32 {
        f32::from(self.0) / 10.0
    }

    fn from_legacy_pixels(pixels: u16, text_size: u16) -> Self {
        let text_size = u32::from(text_size.max(1));
        let rounded = u32::from(pixels)
            .saturating_mul(10)
            .saturating_add(text_size / 2)
            .div_euclid(text_size);
        let tenths = u8::try_from(rounded).unwrap_or(u8::MAX);
        Self(tenths.clamp(Self::MIN.0, Self::MAX.0))
    }
}

impl<'de> Deserialize<'de> for CodeZoomLimit {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let tenths = u8::deserialize(deserializer)?;
        Self::from_tenths(tenths)
            .ok_or_else(|| serde::de::Error::custom("Предел масштаба кода вне диапазона"))
    }
}

#[derive(Deserialize)]
struct StoredAppearance {
    light: bool,
    interface_font: Option<String>,
    code_font: Option<String>,
    text_size: u16,
    maximum_code_zoom_tenths: Option<CodeZoomLimit>,
    maximum_code_text_size: Option<u16>,
    compact: bool,
}

impl TryFrom<StoredAppearance> for Appearance {
    type Error = &'static str;

    fn try_from(stored: StoredAppearance) -> Result<Self, Self::Error> {
        let maximum_code_zoom = if let Some(limit) = stored.maximum_code_zoom_tenths {
            limit
        } else {
            let pixels = stored.maximum_code_text_size.unwrap_or(48);
            if pixels == 0 {
                return Err("Прежний предел размера текста не может быть нулём");
            }
            CodeZoomLimit::from_legacy_pixels(pixels, stored.text_size)
        };
        Ok(Self {
            light: stored.light,
            interface_font: stored.interface_font,
            code_font: stored.code_font,
            text_size: stored.text_size,
            maximum_code_zoom,
            compact: stored.compact,
        })
    }
}

impl AppPreferences {
    pub(crate) fn validate(&self) -> Result<(), PersistenceError> {
        let appearance = &self.appearance;
        if appearance.text_size == 0 {
            return Err(PersistenceError::InvalidPreferences("text_size"));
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

fn invalid_text(value: &str) -> bool {
    value.is_empty() || value.trim() != value || value.chars().any(char::is_control)
}
