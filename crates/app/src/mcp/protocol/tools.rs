use serde_json::{Value, json};

use super::{Error, Params, Reply, text};

#[derive(Clone, Copy)]
enum Field {
    Root,
    Path,
    Query,
    Offset,
    Limit(u64),
}

impl Field {
    const fn key(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Path => "path",
            Self::Query => "query",
            Self::Offset => "offset",
            Self::Limit(_) => "limit",
        }
    }

    fn schema(self) -> Value {
        match self {
            Self::Root => string_schema(ROOT_LENGTH),
            Self::Path => string_schema(PATH_LENGTH),
            Self::Query => string_schema(QUERY_LENGTH),
            Self::Offset => json!({"type":"integer","minimum":0}),
            Self::Limit(max) => json!({"type":"integer","minimum":0,"maximum":max}),
        }
    }

    fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Offset => value.is_u64(),
            Self::Limit(max) => value.as_u64().is_some_and(|n| n <= max),
            Self::Root => text(Some(value), ROOT_LENGTH).is_some_and(segment),
            Self::Path => text(Some(value), PATH_LENGTH).is_some_and(|s| s.split('/').all(segment)),
            Self::Query => text(Some(value), QUERY_LENGTH).is_some(),
        }
    }
}

const ROOT_LENGTH: usize = 128;
const PATH_LENGTH: usize = 4096;
const QUERY_LENGTH: usize = 1024;

fn string_schema(max: usize) -> Value {
    json!({"type":"string","minLength":1,"maxLength":max})
}

fn segment(s: &str) -> bool {
    !matches!(s, "" | "." | "..") && !s.contains(['/', '\\', ':'])
}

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
            .map(|field| (field.key().to_owned(), field.schema()))
            .collect();
        let required = self.required.iter().map(|f| f.key()).collect::<Vec<_>>();
        json!({
            "name":self.name,
            "description":self.description,
            "inputSchema":{
                "type":"object", "properties":properties,
                "required":required, "additionalProperties":false
            }
        })
    }

    fn accepts(&self, args: &Params) -> bool {
        self.required.iter().all(|f| args.contains_key(f.key()))
            && args
                .iter()
                .all(|(key, value)| self.fields().any(|f| f.key() == key && f.accepts(value)))
    }
}

// Регистрация команд, список MCP и проверка вызовов используют один набор имён.
macro_rules! tools {
    ($($name:literal => ($description:literal, $required:expr, $optional:expr)),+ $(,)?) => {
        pub(crate) const TOOLS: &[&str] = &[$($name),+];
        const CATALOG: &[Tool] = &[$(Tool {
            name: $name,
            description: $description,
            required: $required,
            optional: $optional,
        }),+];
    };
}

use Field::{Limit, Offset, Path, Query, Root};

tools! {
    "read_graph" => (
        "Получить идентификаторы корней, файлы и их зависимости. Смещение задаётся в файлах.",
        &[], &[Root, Offset, Limit(200)]
    ),
    "read_selection" => ("Получить выбранные файлы и символы.", &[], &[]),
    "read_file" => (
        "Прочитать файл по идентификатору корня и относительному пути. Смещение и размер в байтах UTF-8.",
        &[Root, Path], &[Offset, Limit(65_536)]
    ),
    "search_files" => ("Найти файлы по подстроке пути.", &[Query], &[Root, Limit(200)]),
    "focus_file" => ("Перейти к файлу по идентификатору корня и относительному пути.", &[Root, Path], &[]),
}

pub(super) fn list() -> Value {
    let tools = CATALOG.iter().map(Tool::definition).collect::<Vec<_>>();
    json!({"tools":tools})
}

pub(super) fn invoke(
    mut fields: Params,
    call: impl FnOnce(&str, Value) -> Result<Value, String>,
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
    if !tool.accepts(object) {
        return Ok(failure(
            "Проверьте аргументы по inputSchema. Укажите путь относительно корня без ..",
        ));
    }
    Ok(call(tool.name, args).map_or_else(
        |_| failure("Не удалось выполнить команду. Проверьте корень и доступность данных."),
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
