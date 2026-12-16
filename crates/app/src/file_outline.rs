use std::{collections::BTreeMap, sync::Arc};

use codeview_analysis::SymbolKind;
use codeview_model::{DependencyKind, DocumentRevision, FileId, Location};
use codeview_search::SearchIndex;
use codeview_source::SourceFile;
use codeview_workspace::RevisionSnapshot;
use gpui_kit::component::{
    ActiveTheme, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, AppContext, Context, Div, InteractiveElement, IntoElement, ParentElement, Render,
    Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    UniformListScrollHandle, WeakEntity, Window, div, rems, uniform_list,
};

use crate::app::{commands::AppCommand, shell::CodeView};

#[derive(Clone)]
struct OutlineRow {
    id: SharedString,
    label: SharedString,
    location: Location,
    line: u32,
    revision: DocumentRevision,
}

struct OutlineInput<'a> {
    snapshot: &'a RevisionSnapshot,
    index: &'a SearchIndex,
    source: &'a SourceFile,
    file: &'a FileId,
}

struct OutlineRows {
    symbols: Arc<[OutlineRow]>,
    imports: Arc<[OutlineRow]>,
}

impl OutlineRows {
    fn prepare(view: &CodeView, file: &FileId) -> Option<Self> {
        let snapshot = view.snapshot.as_deref()?;
        let input = OutlineInput {
            snapshot,
            index: view.search_index.as_deref()?,
            source: snapshot.source().get_file(file)?,
            file,
        };
        Some(Self {
            symbols: symbols(&input),
            imports: imports(&input),
        })
    }
}

fn symbols(input: &OutlineInput<'_>) -> Arc<[OutlineRow]> {
    let revision = input.source.revision();
    let rows = input
        .snapshot
        .symbol_blocks(input.file)
        .iter()
        .filter(|block| matches!(block.kind(), SymbolKind::Function | SymbolKind::Method))
        .filter_map(|block| symbol_row(input, block, revision))
        .collect::<Vec<_>>();
    Arc::from(rows)
}

fn symbol_row(
    input: &OutlineInput<'_>,
    block: &codeview_analysis::SymbolBlock,
    revision: DocumentRevision,
) -> Option<OutlineRow> {
    let range = block.name_range();
    let bytes =
        usize::try_from(range.start().get()).ok()?..usize::try_from(range.end().get()).ok()?;
    let name = input
        .source
        .content()
        .get(bytes)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())?;
    let location = Location::new(input.file.clone(), range);
    let line = input.index.line_number(&location)?.get();
    Some(OutlineRow {
        id: SharedString::from(format!(
            "file-outline-symbol:{}:{}",
            input.index.display_path(input.file),
            range.start().get()
        )),
        label: SharedString::from(name.to_owned()),
        location,
        line,
        revision,
    })
}

fn imports(input: &OutlineInput<'_>) -> Arc<[OutlineRow]> {
    let mut rows = BTreeMap::new();
    let Some(graph) = input.snapshot.graph().files().get(input.file) else {
        return Arc::from([]);
    };
    for dependency in graph.edges().values().filter(|dependency| {
        matches!(
            dependency.kind(),
            DependencyKind::Import | DependencyKind::Include | DependencyKind::Module
        )
    }) {
        if let Some(row) = import_row(input, dependency) {
            rows.entry((
                dependency.range().start().get(),
                dependency.range().end().get(),
            ))
            .or_insert(row);
        }
    }
    Arc::from(rows.into_values().collect::<Vec<_>>())
}

fn import_row(
    input: &OutlineInput<'_>,
    dependency: &codeview_model::DependencyRecord,
) -> Option<OutlineRow> {
    let location = Location::new(input.file.clone(), dependency.range());
    let line = input.index.line_number(&location)?.get();
    Some(OutlineRow {
        id: SharedString::from(format!(
            "file-outline-import:{}:{}",
            input.index.display_path(input.file),
            dependency.range().start().get()
        )),
        label: SharedString::from(dependency.specifier().to_owned()),
        location,
        line,
        revision: input.source.revision(),
    })
}

impl CodeView {
    pub(crate) fn open_file_outline(
        &mut self,
        (file, window): (&FileId, &mut Window),
        cx: &mut Context<'_, Self>,
    ) {
        if !self.documents.contains_key(file) {
            return;
        }
        let Some(rows) = OutlineRows::prepare(self, file) else {
            return;
        };
        self.action(AppCommand::ShowLocalFiles, (window, cx));
        self.navigate_node(&codeview_graph::NodeId::File(file.clone()), cx);
        let owner = cx.weak_entity();
        let Some(index) = &self.search_index else {
            return;
        };
        let file_path = SharedString::from(index.display_path(file).into_owned());
        let outline = cx.new(|_| FileOutlineView {
            owner,
            file_path,
            rows,
            selected: None,
            symbol_scroll: UniformListScrollHandle::default(),
            import_scroll: UniformListScrollHandle::default(),
        });
        self.outline = Some(outline);
        cx.notify();
    }
}

#[derive(Clone, Copy)]
enum SectionKind {
    Symbols,
    Imports,
}

struct SectionSpec {
    title: &'static str,
    empty_message: &'static str,
    list_id: &'static str,
}

impl SectionKind {
    const fn spec(self) -> SectionSpec {
        match self {
            Self::Symbols => SectionSpec {
                title: "Outline",
                empty_message: "No functions in this file",
                list_id: "file-outline-symbols",
            },
            Self::Imports => SectionSpec {
                title: "Incoming lines",
                empty_message: "No imports in this file",
                list_id: "file-outline-imports",
            },
        }
    }
}

pub(super) struct FileOutlineView {
    owner: WeakEntity<CodeView>,
    file_path: SharedString,
    rows: OutlineRows,
    selected: Option<SharedString>,
    symbol_scroll: UniformListScrollHandle,
    import_scroll: UniformListScrollHandle,
}

impl FileOutlineView {
    fn section(&self, kind: SectionKind, cx: &Context<'_, Self>) -> Div {
        let (rows, scroll) = match kind {
            SectionKind::Symbols => (&self.rows.symbols, &self.symbol_scroll),
            SectionKind::Imports => (&self.rows.imports, &self.import_scroll),
        };
        let spec = kind.spec();
        let section = v_flex()
            .gap_1()
            .child(div().text_xs().font_semibold().child(spec.title));
        if rows.is_empty() {
            return section.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(spec.empty_message),
            );
        }
        let visible = u8::try_from(rows.len()).unwrap_or(u8::MAX).min(8);
        section.child(
            uniform_list(
                spec.list_id,
                rows.len(),
                cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                    let rows = match kind {
                        SectionKind::Symbols => &view.rows.symbols,
                        SectionKind::Imports => &view.rows.imports,
                    };
                    range
                        .filter_map(|ix| rows.get(ix).map(|row| view.row(row, cx)))
                        .collect()
                }),
            )
            .track_scroll(scroll)
            .w_full()
            .h(rems(2. * f32::from(visible))),
        )
    }

    fn row(&self, row: &OutlineRow, cx: &Context<'_, Self>) -> AnyElement {
        let location = row.location.clone();
        let line = row.line;
        let revision = row.revision;
        let label = format!("{}:{}", self.file_path, row.line);
        let owner = self.owner.clone();
        let selected = self.selected.as_ref() == Some(&row.id);
        let row_id = row.id.clone();
        let button = Button::new(SharedString::from(format!("{}-button", row.id)))
            .ghost()
            .small()
            .selected(selected)
            .w_full()
            .h_8()
            .accessibility_label(format!("{} · {label}", row.label))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(div().min_w_0().flex_1().truncate().child(row.label.clone()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(row.line.to_string()),
                    ),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                view.selected = Some(row_id.clone());
                cx.notify();
                if let Err(error) = owner.update(cx, |view, cx| {
                    let current = view.snapshot.as_ref().is_some_and(|snapshot| {
                        snapshot
                            .source()
                            .get_file(location.file())
                            .is_some_and(|source| source.revision() == revision)
                    }) && view.search_index.as_ref().is_some_and(|index| {
                        index
                            .line_number(&location)
                            .is_some_and(|current| current.get() == line)
                    });
                    if current {
                        view.navigate_location(&location, cx);
                    }
                }) {
                    tracing::debug!(%error, "File Outline закрыт до перехода");
                }
            }));
        div()
            .id(row.id.clone())
            .role(Role::ListBoxOption)
            .aria_selected(selected)
            .test_support()
            .w_full()
            .child(button)
            .into_any_element()
    }
}

impl Render for FileOutlineView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_4()
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_sm()
                    .font_semibold()
                    .child(self.file_path.clone()),
            )
            .child(self.section(SectionKind::Symbols, cx))
            .child(self.section(SectionKind::Imports, cx))
    }
}

#[cfg(test)]
mod tests;
