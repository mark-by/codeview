use serde_json::{Value, json};

use super::{Params, ToolError, parse_root, text};

#[derive(Clone, Copy)]
pub(super) struct Field {
    pub(super) key: &'static str,
    description: &'static str,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Kind {
    Text(usize),
    Body(usize),
    Files,
    Root(usize),
    Path(usize),
    Integer,
    Bounded(u64),
}

impl Field {
    const fn new(key: &'static str, description: &'static str, kind: Kind) -> Self {
        Self {
            key,
            description,
            kind,
        }
    }

    pub(super) fn schema(self) -> Value {
        let description = self.description;
        match self.kind {
            Kind::Text(max) | Kind::Body(max) | Kind::Root(max) | Kind::Path(max) => {
                json!({"type":"string","minLength":1,"maxLength":max,"description":description})
            }
            Kind::Files => {
                json!({"type":"array","items":note_file_schema(),"description":description})
            }
            Kind::Integer => json!({"type":"integer","minimum":0,"description":description}),
            Kind::Bounded(max) => {
                json!({"type":"integer","minimum":0,"maximum":max,"description":description})
            }
        }
    }

    pub(super) fn required_value(self, args: &Params) -> Result<&Value, ToolError> {
        let error = if matches!(self.kind, Kind::Root(_)) {
            ToolError::InvalidRoot
        } else {
            ToolError::InvalidArguments
        };
        args.get(self.key).ok_or(error)
    }

    pub(super) fn validate(self, value: &Value) -> Result<(), ToolError> {
        let valid = match self.kind {
            Kind::Text(max) => text(Some(value), max).is_some(),
            Kind::Body(max) => value.as_str().is_some_and(|body| valid_body(body, max)),
            Kind::Files => return validate_files(value),
            Kind::Root(_) => return parse_root(value).map(|_| ()),
            Kind::Path(max) => text(Some(value), max).is_some_and(valid_path),
            Kind::Integer => value.is_u64(),
            Kind::Bounded(max) => value.as_u64().is_some_and(|number| number <= max),
        };
        valid.then_some(()).ok_or(ToolError::InvalidArguments)
    }
}

pub(super) const TITLE: Field = Field::new("title", "Непустой заголовок заметки.", Kind::Text(256));
pub(super) const BODY: Field = Field::new(
    "body",
    "Непустой текст заметки в Markdown.",
    Kind::Body(65_536),
);
pub(super) const NOTE: Field = Field::new(
    "id",
    "Идентификатор заметки из list_notes или publish_note.",
    Kind::Text(64),
);
pub(super) const FILES: Field = Field::new(
    "files",
    "Необязательный список файлов для показа на холсте. Он не зависит от ссылок в тексте заметки.",
    Kind::Files,
);
pub(super) const ROOT: Field = Field::new(
    "root",
    "Передайте UUID из поля root ответа list_roots, а не имя папки из поля name.",
    Kind::Root(128),
);
pub(super) const PATH: Field = Field::new(
    "path",
    "Точный относительный путь из search_files или read_graph. Используйте разделитель `/`. Не указывайте абсолютный путь или сегменты `.` и `..`.",
    Kind::Path(4096),
);
pub(super) const QUERY: Field = Field::new(
    "query",
    "Непустая подстрока относительного пути файла. Поиск учитывает регистр и не ищет по содержимому.",
    Kind::Text(1024),
);
pub(super) const OFFSET: Field = Field::new(
    "offset",
    "Число элементов, которые нужно пропустить. По умолчанию 0.",
    Kind::Integer,
);
pub(super) const BYTE_OFFSET: Field = Field::new(
    "offset",
    "Начальное смещение в байтах UTF-8. Укажите границу символа. По умолчанию 0.",
    Kind::Integer,
);
pub(super) const BYTE_LIMIT: Field = Field::new(
    "limit",
    "Максимальное число байтов UTF-8 в ответе. По умолчанию 16384, максимум 65536.",
    Kind::Bounded(65_536),
);

pub(super) const fn list_limit(max: u64) -> Field {
    Field::new(
        "limit",
        "Максимальное число элементов в ответе. По умолчанию 50.",
        Kind::Bounded(max),
    )
}

const VERSION: Field = Field::new(
    "version",
    "Актуальное значение version из read_file для этого файла. Обязательно, если передано fragments.",
    Kind::Text(128),
);
const SYMBOL: Field = Field::new(
    "symbol",
    "Точное имя функции или метода в файле. Имя должно определять один символ.",
    Kind::Text(1024),
);

fn valid_body(body: &str, max: usize) -> bool {
    !body.trim().is_empty() && body.len() <= max && !body.contains('\0')
}

fn valid_path(path: &str) -> bool {
    path.split('/')
        .all(|segment| !matches!(segment, "" | "." | "..") && !segment.contains(['/', '\\', ':']))
}

fn note_file_schema() -> Value {
    let start = json!({"type":"integer","minimum":1,"description":"Первая строка фрагмента. Нумерация с 1."});
    let end = json!({"type":"integer","minimum":1,"description":"Последняя строка фрагмента. Она входит в диапазон."});
    json!({
        "type":"object",
        "properties":{
            "root":ROOT.schema(),
            "path":PATH.schema(),
            "version":VERSION.schema(),
            "fragments":{
                "type":"array",
                "description":"Необязательный список непустых диапазонов строк или символов. Без него CodeView показывает файл целиком.",
                "minItems":1,
                "items":{"oneOf":[
                    {"type":"object","properties":{"symbol":SYMBOL.schema()},
                     "required":["symbol"],"additionalProperties":false},
                    {"type":"object","properties":{"start":start,"end":end},
                     "required":["start","end"],"additionalProperties":false}
                ]}
            }
        },
        "required":["root","path"],
        "dependentRequired":{"fragments":["version"]},
        "additionalProperties":false
    })
}

fn validate_files(value: &Value) -> Result<(), ToolError> {
    let files = value.as_array().ok_or(ToolError::InvalidArguments)?;
    files.iter().try_for_each(validate_file)
}

fn validate_file(value: &Value) -> Result<(), ToolError> {
    let fields = value.as_object().ok_or(ToolError::InvalidArguments)?;
    ROOT.validate(ROOT.required_value(fields)?)?;
    PATH.validate(PATH.required_value(fields)?)?;
    if !fields
        .keys()
        .all(|key| matches!(key.as_str(), "root" | "path" | "version" | "fragments"))
    {
        return Err(ToolError::InvalidArguments);
    }
    validate_fragment_selection(fields)
}

fn validate_fragment_selection(fields: &Params) -> Result<(), ToolError> {
    let version = fields.get(VERSION.key);
    if let Some(version) = version {
        VERSION.validate(version)?;
    }
    let Some(value) = fields.get("fragments") else {
        return Ok(());
    };
    let fragments = value.as_array().ok_or(ToolError::InvalidArguments)?;
    let valid = version.is_some() && !fragments.is_empty() && fragments.iter().all(valid_fragment);
    valid.then_some(()).ok_or(ToolError::InvalidArguments)
}

fn valid_fragment(value: &Value) -> bool {
    let Some(fields) = value.as_object() else {
        return false;
    };
    match (fields.len(), fields.get("symbol")) {
        (1, Some(symbol)) => SYMBOL.validate(symbol).is_ok(),
        (2, None) => fields
            .get("start")
            .and_then(Value::as_u64)
            .zip(fields.get("end").and_then(Value::as_u64))
            .is_some_and(|(start, end)| start > 0 && start <= end),
        _ => false,
    }
}
