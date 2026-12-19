use std::fmt::{self, Write as _};

pub(super) const SECTIONS: usize = 16;

pub(super) fn agent_markdown(file_link: &str, symbol_link: &str) -> Result<String, fmt::Error> {
    let mut body = String::new();
    for section in 1..=SECTIONS {
        write!(
            body,
            "## Раздел {section}. Запуск приложения\n\n\
                 В этом разделе описан путь от открытия проекта до обработки запроса. \
                 Исходный файл {file_link} содержит точку входа, а {symbol_link} \
                 обрабатывает запрос после загрузки рабочей области.\n\n\
                 Панель показывает исходный текст заметки. \
                 Проверяем перенос абзацев и положение ссылок при прокрутке.\n\n"
        )?;
    }
    Ok(body)
}
