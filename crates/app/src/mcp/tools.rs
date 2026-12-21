use codeview_commands::{CommandId, CommandOrigin, DispatchContext, WorkspaceContext};
use codeview_model::{DependencyTarget, DocumentRevision, FileId, RelativePath, RootId};
use codeview_persistence::{NoteId, NoteSource};
use codeview_search::PathId;
use codeview_workspace::RevisionSnapshot;
use gpui_kit::Context;
use serde_json::{Value, json};

use crate::CodeView;
use crate::app::notes::{NoteAction, projection};

use super::{
    note_files::note_files,
    protocol::{ToolError, parse_root},
};

fn file_value(file: &FileId) -> Value {
    json!({"root":file.root(), "path":file.path().as_str()})
}

fn list_roots(snapshot: &RevisionSnapshot) -> Value {
    let roots = snapshot
        .roots()
        .iter()
        .map(|root| {
            let name = root
                .path()
                .file_name()
                .map_or_else(Default::default, std::ffi::OsStr::to_string_lossy);
            json!({"root":root.id(),"name":name})
        })
        .collect::<Vec<_>>();
    json!({"roots":roots})
}

fn note_id(args: &Value) -> Result<NoteId, String> {
    args.get("id")
        .and_then(Value::as_str)
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| "Invalid note id".into())
}

fn number(args: &Value, key: &str, fallback: usize) -> usize {
    args.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(fallback)
}

fn file_id(root: Option<RootId>, args: &Value) -> Result<FileId, ToolError> {
    let root = root.ok_or(ToolError::InvalidRoot)?;
    let raw = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or("Missing path")?;
    let path = RelativePath::new(raw).map_err(|_| "Invalid relative path")?;
    Ok(FileId::new(root, path))
}

fn requested_root(snapshot: &RevisionSnapshot, args: &Value) -> Result<Option<RootId>, ToolError> {
    let Some(value) = args.get("root") else {
        return Ok(None);
    };
    let id = parse_root(value)?;
    if snapshot.root_revision_for(id).is_none() {
        return Err(ToolError::UnknownRoot);
    }
    Ok(Some(id))
}

impl CodeView {
    #[cfg(test)]
    pub(in crate::app) fn mcp_call(
        &mut self,
        (tool, args): (&str, Value),
        cx: &mut Context<'_, Self>,
    ) -> Result<Value, ToolError> {
        self.mcp_request((None, tool, args), cx)
    }

    pub(in crate::app) fn mcp_request(
        &mut self,
        (author, tool, args): (Option<(u64, String)>, &str, Value),
        cx: &mut Context<'_, Self>,
    ) -> Result<Value, ToolError> {
        let (snapshot, root) = self.authorize_mcp(tool, &args)?;
        match tool {
            "list_roots" => Ok(list_roots(snapshot)),
            "read_graph" | "search_files" => Ok(self.mcp_files((snapshot, root), (tool, &args))),
            "read_selection" => Ok(self.mcp_selection(cx)),
            "read_file" | "focus_file" => self.mcp_document((tool, root, &args), cx),
            _ => self.mcp_note_request((author, tool, args), cx),
        }
    }

    fn mcp_note_request(
        &mut self,
        (author, tool, args): (Option<(u64, String)>, &str, Value),
        cx: &mut Context<'_, Self>,
    ) -> Result<Value, ToolError> {
        match tool {
            "list_notes" => Ok(self.mcp_notes(&args)),
            "show_note_files" => self.mcp_show_note_files(&args, cx),
            "publish_note" | "update_note" => self.mcp_edit_note((author, tool, args), cx),
            _ => Err("Tool not allowed".into()),
        }
    }

    fn authorize_mcp(
        &self,
        tool: &str,
        args: &Value,
    ) -> Result<(&RevisionSnapshot, Option<RootId>), ToolError> {
        if self.workspace_load.opening {
            return Err(ToolError::WorkspaceLoading);
        }
        let snapshot = self
            .snapshot
            .as_deref()
            .ok_or(ToolError::WorkspaceUnavailable)?;
        if self.prepared_revision.is_none() {
            return Err(ToolError::WorkspaceLoading);
        }
        let root = requested_root(snapshot, args)?;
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
        Ok((snapshot, root))
    }

    fn mcp_show_note_files(
        &mut self,
        args: &Value,
        cx: &mut Context<'_, Self>,
    ) -> Result<Value, ToolError> {
        self.focus_note_by_id(note_id(args)?, cx)?;
        Ok(json!({"focused":true}))
    }

    fn mcp_notes(&self, args: &Value) -> Value {
        let notes = self
            .settings
            .iter()
            .flat_map(codeview_persistence::WorkspaceSettings::notes)
            .filter(|note| !note.trashed())
            .skip(number(args, "offset", 0))
            .take(number(args, "limit", 50).min(100))
            .map(|note| {
                json!({
                    "id": note.id().to_string(),
                    "title": note.title(),
                    "created": note.created_at()
                })
            })
            .collect::<Vec<_>>();
        json!({"notes":notes})
    }

    fn mcp_note_action(
        &self,
        client: u64,
        (tool, args): (&str, &Value),
    ) -> Result<NoteAction, String> {
        let field = |key| {
            args.get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or("Missing note field")
        };
        let title = field("title")?;
        let body = field("body")?;
        if tool == "update_note" {
            let id = note_id(args)?;
            if self.mcp.authors.get(&id) != Some(&client) {
                return Err("Not the note owner".into());
            }
            Ok(NoteAction::Update(id, title, body))
        } else {
            Ok(NoteAction::Add(title, body))
        }
    }

    fn mcp_edit_note(
        &mut self,
        (author, tool, mut args): (Option<(u64, String)>, &str, Value),
        cx: &mut Context<'_, Self>,
    ) -> Result<Value, ToolError> {
        let (client, name) = author.ok_or("Client not initialized")?;
        let action = self.mcp_note_action(client, (tool, &args))?;
        let files = self.mcp_note_files(&action, &mut args)?;
        let source = NoteSource::Agent(name);
        let id = self
            .edit_notes_with_files((action, source, files), cx)?
            .ok_or("Missing note id")?;
        self.mcp.authors.insert(id, client);
        Ok(json!({"id":id.to_string()}))
    }

    fn mcp_note_files(
        &self,
        action: &NoteAction,
        args: &mut Value,
    ) -> Result<Option<projection::Files>, ToolError> {
        let snapshot = self
            .snapshot
            .as_deref()
            .ok_or(ToolError::WorkspaceUnavailable)?;
        let files = note_files(snapshot, args)?;
        if let NoteAction::Update(id, ..) = action
            && files.is_none()
        {
            let note = self.note_for_focus(*id)?;
            projection::check_revisions(snapshot, note.fragments())?;
        }
        Ok(files)
    }

    fn mcp_files(
        &self,
        (snapshot, root): (&RevisionSnapshot, Option<RootId>),
        (tool, args): (&str, &Value),
    ) -> Value {
        let query = args.get("query").and_then(Value::as_str).unwrap_or("");
        let limit = number(args, "limit", 50).min(200);
        let offset = number(args, "offset", 0);
        let mut files = self
            .source_graph
            .files()
            .iter()
            .filter(|(file, _)| {
                root.is_none_or(|id| id == file.root()) && file.path().as_str().contains(query)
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
            .map(codeview_persistence::WorkspaceRoot::id)
            .collect::<Vec<_>>();
        json!({"roots":roots,"files":page,"more":files.next().is_some(),"revision":snapshot.root_revision().get()})
    }

    fn mcp_selection(&self, cx: &Context<'_, Self>) -> Value {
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
        json!({"files":files,"symbols":symbols})
    }

    fn mcp_document(
        &mut self,
        (tool, root, args): (&str, Option<RootId>, &Value),
        cx: &mut Context<'_, Self>,
    ) -> Result<Value, ToolError> {
        let id = file_id(root, args)?;
        let text = self.documents.get(&id).ok_or("File not in workspace")?;
        if tool == "focus_file" {
            self.navigate_path(&PathId::File(id), cx);
            return Ok(json!({"focused":true}));
        }
        let offset = number(args, "offset", 0);
        let limit = number(args, "limit", 16_384).min(65_536);
        let end = text.floor_char_boundary(offset.saturating_add(limit));
        let slice = text.get(offset..end).ok_or("Invalid UTF-8 byte offset")?;
        let revision = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.source().get_file(&id))
            .filter(|file| {
                file.text()
                    .is_ok_and(|current| std::sync::Arc::ptr_eq(current, text))
            })
            .map_or_else(
                || DocumentRevision::from_content(text.as_bytes()),
                codeview_source::SourceFile::revision,
            );
        let version = projection::version(revision);
        Ok(json!({"text":slice,"offset":offset,"next":end,"more":end<text.len(),"version":version}))
    }
}
