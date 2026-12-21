use serde_json::{Value, json};

use super::fields::{
    BODY, BYTE_LIMIT, BYTE_OFFSET, FILES, Field, NOTE, OFFSET, PATH, QUERY, ROOT, TITLE, list_limit,
};
use super::{Error, Params, Reply, ToolError};

struct Tool {
    name: &'static str,
    description: &'static str,
    required: &'static [Field],
    optional: &'static [Field],
}

impl Tool {
    fn fields(&self) -> impl Iterator<Item = Field> {
        self.required.iter().chain(self.optional).copied()
    }

    fn definition(&self) -> Value {
        let properties: Params = self
            .fields()
            .map(|field| (field.key.to_owned(), field.schema()))
            .collect();
        let required = self
            .required
            .iter()
            .map(|field| field.key)
            .collect::<Vec<_>>();
        json!({
            "name":self.name,
            "description":self.description,
            "inputSchema":{
                "type":"object", "properties":properties,
                "required":required, "additionalProperties":false
            }
        })
    }

    fn validate(&self, args: &Params) -> Result<(), ToolError> {
        for field in self.required {
            field.required_value(args)?;
        }
        for (key, value) in args {
            self.fields()
                .find(|field| field.key == key)
                .ok_or(ToolError::InvalidArguments)?
                .validate(value)?;
        }
        Ok(())
    }
}

// Регистрация команд, список MCP и проверка вызовов используют один набор имён.
macro_rules! tools {
    ($($name:literal => ($description:expr, $required:expr, $optional:expr $(,)?)),+ $(,)?) => {
        pub(in crate::app::mcp) const TOOLS: &[&str] = &[$($name),+];
        const CATALOG: &[Tool] = &[$(Tool {
            name: $name,
            description: $description,
            required: $required,
            optional: $optional,
        }),+];
    };
}

tools! {
    "list_roots" => (concat!(
        "Сначала вызовите list_roots без аргументов. Ответ содержит массив roots. ",
        "В каждом элементе root — UUID, name — имя папки без пути. Имена могут совпадать. ",
        "В других вызовах передайте UUID из root, а не name.",
    ), &[], &[]),
    "publish_note" => (concat!(
        "Создаёт заметку Markdown и возвращает её id. Передайте title и body. ",
        "Для ссылки на код сначала вызовите list_roots и возьмите UUID из поля root. ",
        "Найдите точный относительный путь через search_files. ",
        "Ссылка: [имя](codeview://UUID/путь#L16) или [имя](codeview://UUID/путь#symbol=имя). ",
        "Необязательное поле files задаёт файлы для показа независимо от ссылок. ",
        "Для fragments передайте version из read_file того же файла.",
    ), &[TITLE, BODY], &[FILES]),
    "update_note" => (concat!(
        "Обновляет заметку по id. Можно обновлять только заметки, созданные вами в текущем соединении MCP. ",
        "Передайте новый title и body. Если files не передан, CodeView сохраняет список, если фрагменты не устарели. ",
        "Передайте пустой массив, чтобы очистить список. Для новых или устаревших fragments возьмите актуальный version из read_file.",
    ), &[NOTE, TITLE, BODY], &[FILES]),
    "show_note_files" => (concat!(
        "Показывает на холсте файлы и фрагменты заметки по id. Использует список files, а не ссылки в Markdown. ",
        "Если фрагменты устарели, прочитайте файл через read_file и попросите автора обновить заметку.",
    ), &[NOTE], &[]),
    "list_notes" => (concat!(
        "Возвращает список активных заметок с id, title и created. ",
        "Необязательные offset и limit задаются в заметках: по умолчанию 0 и 50. Максимум limit — 100. ",
        "Для следующей страницы увеличьте offset на число полученных заметок.",
    ), &[], &[OFFSET, list_limit(100)]),
    "read_graph" => (
        concat!(
            "Возвращает страницу файлов графа и до 100 разрешённых зависимостей каждого файла. ",
            "Сначала вызовите list_roots. Необязательный root — UUID из ответа. Без root возвращает файлы всех корней. ",
            "Необязательные offset и limit задаются в файлах: по умолчанию 0 и 50. Максимум limit — 200. ",
            "Если more равно true, увеличьте offset на число полученных файлов.",
        ),
        &[], &[ROOT, OFFSET, list_limit(200)]
    ),
    "read_selection" => (
        "Возвращает текущее выделение на холсте: до 200 файлов и до 100 символов. Не требует аргументов.",
        &[], &[],
    ),
    "read_file" => (
        concat!(
            "Читает открытый в рабочей области файл. Сначала вызовите list_roots и возьмите UUID из поля root. ",
            "Укажите точный относительный path из search_files или read_graph. ",
            "Необязательные offset и limit задаются в байтах UTF-8: по умолчанию 0 и 16384. Максимум limit — 65536. ",
            "Если more равно true, передайте next как offset следующего вызова. Поле version относится ко всему файлу.",
        ),
        &[ROOT, PATH], &[BYTE_OFFSET, BYTE_LIMIT]
    ),
    "search_files" => (
        concat!(
            "Ищет файлы по подстроке относительного пути query с учётом регистра. Сначала вызовите list_roots. ",
            "Необязательный root — UUID из поля root ответа. Без root ищет по всем открытым корням. ",
            "Необязательный limit по умолчанию 50 файлов, максимум 200. Если more равно true, уточните query или увеличьте limit. ",
            "Передайте root и path найденного файла в read_file без изменений.",
        ),
        &[QUERY], &[ROOT, list_limit(200)]
    ),
    "focus_file" => (
        concat!(
            "Переходит к файлу на холсте. Сначала вызовите list_roots и возьмите UUID из поля root, а не name. ",
            "Укажите точный относительный path из search_files или read_graph.",
        ),
        &[ROOT, PATH], &[],
    ),
}

pub(super) fn list() -> Value {
    let tools = CATALOG.iter().map(Tool::definition).collect::<Vec<_>>();
    json!({"tools":tools})
}

pub(super) fn invoke(
    mut fields: Params,
    call: impl FnOnce(&str, Value) -> Result<Value, ToolError>,
) -> Reply {
    let Some(Value::String(name)) = fields.remove("name") else {
        return Err(Error::Params);
    };
    let tool = CATALOG
        .iter()
        .find(|t| t.name == name)
        .ok_or(Error::Params)?;
    let args = fields.remove("arguments").unwrap_or_else(|| json!({}));
    let object = args.as_object().ok_or(Error::Params)?;
    if !fields.is_empty() {
        return Err(Error::Params);
    }
    if let Err(error) = tool.validate(object) {
        return Ok(failure(error.message()));
    }
    Ok(call(tool.name, args).map_or_else(
        |error| failure(error.message()),
        |value| match super::encode(&value).map(String::from_utf8) {
            Ok(Ok(text)) => json!({"content":[{"type":"text","text":text}],"isError":false}),
            _ => failure(TOO_LARGE),
        },
    ))
}

const TOO_LARGE: &str = "Ответ слишком большой. Уменьшите limit.";

fn failure(message: &str) -> Value {
    json!({"content":[{"type":"text","text":message}],"isError":true})
}

pub(super) fn too_large(id: &Value) -> Vec<u8> {
    let result = failure(TOO_LARGE);
    json!({"jsonrpc":"2.0","id":id,"result":result})
        .to_string()
        .into_bytes()
}
