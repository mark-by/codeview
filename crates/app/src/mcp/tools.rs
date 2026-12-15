use codeview_commands::{CommandId, CommandOrigin, DispatchContext, WorkspaceContext};
use codeview_model::{DependencyTarget, FileId, RelativePath, RootId};
use codeview_search::PathId;
use gpui_kit::Context;
use serde_json::{Value, json};

use crate::CodeView;

fn file_value(file: &FileId) -> Value {
    json!({"root":file.root(), "path":file.path().as_str()})
}

fn number(args: &Value, key: &str, fallback: usize) -> usize {
    args.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(fallback)
}

fn file_id(root: Option<RootId>, args: &Value) -> Result<FileId, String> {
    let root = root.ok_or("Missing root")?;
    let raw = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or("Missing path")?;
    let path = RelativePath::new(raw).map_err(|_| "Invalid relative path")?;
    Ok(FileId::new(root, path))
}

impl CodeView {
    pub(crate) fn mcp_call(
        &mut self,
        (tool, args): (&str, Value),
        cx: &mut Context<'_, Self>,
    ) -> Result<Value, String> {
        let snapshot = self.snapshot.as_ref().ok_or("Workspace unavailable")?;
        if self.opening || self.prepared_revision.is_none() {
            return Err("Workspace is loading".into());
        }
        let root = args
            .get("root")
            .map(|value| {
                let id: RootId =
                    serde_json::from_value(value.clone()).map_err(|_| "Invalid root")?;
                if snapshot.root_revision_for(id).is_none() {
                    return Err("Unknown root");
                }
                Ok(id)
            })
            .transpose()?;
        let workspace = WorkspaceContext::new(
            root.unwrap_or_else(|| snapshot.root().id()),
            snapshot.root_revision(),
        );
        let context = DispatchContext::new(CommandOrigin::Mcp).with_workspace(workspace);
        let id = CommandId::new(&format!("mcp.{tool}")).map_err(|_| "Invalid tool")?;
        self.commands
            .as_ref()
            .ok_or("Registry unavailable")?
            .dispatch(&id, &context)
            .map_err(|_| "Tool not allowed")?;
        match tool {
            "read_graph" | "search_files" => {
                let query = args.get("query").and_then(Value::as_str).unwrap_or("");
                let limit = number(&args, "limit", 50).min(200);
                let offset = number(&args, "offset", 0);
                let mut files = self
                    .source_graph
                    .files()
                    .iter()
                    .filter(|(file, _)| {
                        root.is_none_or(|id| id == file.root())
                            && file.path().as_str().contains(query)
                    })
                    .skip(offset);
                let page: Vec<_> = files
                    .by_ref()
                    .take(limit)
                    .map(|(file, graph)| {
                        let mut item = file_value(file);
                        if tool == "read_graph" {
                            let targets = graph
                                .edges()
                                .values()
                                .filter_map(|edge| {
                                    let DependencyTarget::Resolved(target) = edge.target() else {
                                        return None;
                                    };
                                    Some(file_value(target))
                                })
                                .take(100)
                                .collect::<Vec<_>>();
                            if let Some(fields) = item.as_object_mut() {
                                fields.insert("dependencies".into(), Value::Array(targets));
                            }
                        }
                        item
                    })
                    .collect();
                let roots = snapshot
                    .roots()
                    .iter()
                    .map(|root| root.id())
                    .collect::<Vec<_>>();
                Ok(
                    json!({"roots":roots,"files":page,"more":files.next().is_some(),"revision":snapshot.root_revision().get()}),
                )
            }
            "read_selection" => {
                let selection = self.canvas.read(cx).state().selection();
                let files: Vec<_> = selection
                    .selected_files()
                    .take(200)
                    .map(file_value)
                    .collect();
                let symbols: Vec<_> = selection
                    .selected_symbols()
                    .take(100)
                    .map(|symbol| json!({"file":file_value(symbol.file()),"path":symbol.path()}))
                    .collect();
                Ok(json!({"files":files,"symbols":symbols}))
            }
            "read_file" => {
                let id = file_id(root, &args)?;
                let text = self.documents.get(&id).ok_or("File not in workspace")?;
                let offset = number(&args, "offset", 0);
                let limit = number(&args, "limit", 16384).min(65536);
                let mut end = offset.saturating_add(limit).min(text.len());
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                let slice = text.get(offset..end).ok_or("Invalid UTF-8 byte offset")?;
                Ok(json!({"text":slice,"offset":offset,"next":end,"more":end<text.len()}))
            }
            "focus_file" => {
                let id = file_id(root, &args)?;
                if !self.documents.contains_key(&id) {
                    return Err("File not in workspace".into());
                }
                self.navigate_path(&PathId::File(id), cx);
                Ok(json!({"focused":true}))
            }
            _ => Err("Tool not allowed".into()),
        }
    }
}
