use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use codeview_persistence::{Note, NoteId, NoteSource, WorkspaceSettings};
use gpui_kit::{
    Bounds, Context, Entity, ListAlignment, ListState, Pixels, component::text::TextViewState, px,
};

use crate::CodeView;
pub(super) use links::markdown_link;
use links::{Link, Target};

mod connector;
mod explanation;
mod links;
mod panel;
pub(super) mod projection;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum NoteFilter {
    #[default]
    All,
    Human,
    Agent,
    Trash,
}

type LinkKey = (NoteId, usize);
type MeasuredLink = (LinkKey, Bounds<Pixels>);
type MarkdownDocuments = BTreeMap<NoteId, Vec<(usize, Entity<TextViewState>)>>;
const HIDE_HIGHLIGHTS: &str = "hide-note-highlights";

pub(super) struct Notes {
    pub(crate) open: bool,
    filter: NoteFilter,
    pub(crate) active: Option<NoteId>,
    stale_fragments: Option<NoteId>,
    highlighted: Option<NoteId>,
    scroll: ListState,
    markdown: MarkdownDocuments,
    collapsed: BTreeSet<NoteId>,
    links: BTreeMap<NoteId, Vec<Link>>,
    hovered: Option<LinkKey>,
    curve_hover: Option<LinkKey>,
    link_focus: Option<LinkKey>,
    pinned: BTreeSet<LinkKey>,
    explanations: Vec<explanation::Explanation>,
    excerpt: Option<explanation::Hover>,
    bounds: Rc<RefCell<Vec<MeasuredLink>>>,
    viewport: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Default for Notes {
    fn default() -> Self {
        Self {
            open: false,
            filter: NoteFilter::All,
            active: None,
            stale_fragments: None,
            highlighted: None,
            scroll: ListState::new(0, ListAlignment::Top, px(100.)),
            markdown: BTreeMap::new(),
            collapsed: BTreeSet::new(),
            links: BTreeMap::new(),
            hovered: None,
            curve_hover: None,
            link_focus: None,
            pinned: BTreeSet::new(),
            explanations: Vec::new(),
            excerpt: None,
            bounds: Rc::default(),
            viewport: Rc::default(),
        }
    }
}

#[derive(Clone)]
pub(super) enum NoteAction {
    Close,
    Filter(NoteFilter),
    Add(String, String),
    Update(NoteId, String, String),
    Trash(NoteId),
    Restore(NoteId),
    TrashAll,
    Collapse(NoteId),
    CollapseAll(bool),
    Highlights(bool),
    Focus(NoteId),
    Follow(NoteId, usize),
    Pin(LinkKey),
    FollowAndPin(LinkKey),
    SelectLinks(NoteId),
    ClearLinks(NoteId),
    Fit(NoteId, usize),
    Hover(NoteId, usize, bool),
}

impl Notes {
    fn set_filter(&mut self, filter: NoteFilter) {
        if self.filter != filter {
            self.filter = filter;
            self.scroll.reset(0);
        }
    }

    fn clear_links(&mut self, id: NoteId) {
        self.pinned.retain(|key| key.0 != id);
        self.curve_hover = self.curve_hover.filter(|key| key.0 != id);
        self.hovered = self.hovered.filter(|key| key.0 != id);
        self.link_focus = self.link_focus.filter(|key| key.0 != id);
    }

    fn toggle_collapsed(&mut self, id: NoteId) {
        if !self.collapsed.remove(&id) {
            self.collapsed.insert(id);
            self.clear_links(id);
        }
        self.scroll.remeasure();
    }

    fn collapse_all(&mut self, collapse: bool, settings: Option<&WorkspaceSettings>) {
        self.collapsed.clear();
        if collapse && let Some(settings) = settings {
            self.reset_panel_selection();
            self.collapsed.extend(settings.notes().iter().map(Note::id));
        }
        self.scroll.remeasure();
    }

    fn toggle_pin(&mut self, key: LinkKey) {
        if !self.pinned.remove(&key) {
            self.pinned.insert(key);
        }
    }

    fn reset_panel_selection(&mut self) {
        self.pinned.clear();
        self.curve_hover = None;
        self.hovered = None;
        self.link_focus = None;
        self.highlighted = None;
    }
}

impl CodeView {
    fn note_highlights(&self) -> bool {
        self.settings
            .as_ref()
            .is_none_or(|settings| !settings.filters().display().is_active(HIDE_HIGHLIGHTS))
    }

    pub(crate) fn dismiss_note_links(&mut self, cx: &mut Context<'_, Self>) -> bool {
        if self.notes.pinned.is_empty() {
            return false;
        }
        self.notes.reset_panel_selection();
        cx.notify();
        true
    }

    pub(crate) fn toggle_notes(&mut self, cx: &mut Context<'_, Self>) {
        self.notes.open = !self.notes.open;
        if !self.notes.open {
            self.notes.reset_panel_selection();
        }
        cx.notify();
    }

    pub(crate) fn refresh_note_links(&mut self, cx: &mut Context<'_, Self>) {
        self.notes.hovered = None;
        self.notes.curve_hover = None;
        self.notes.link_focus = None;
        self.notes.excerpt = None;
        self.notes.links = self
            .settings
            .iter()
            .flat_map(WorkspaceSettings::notes)
            .map(|note| {
                let links = if note.trashed() {
                    Vec::new()
                } else {
                    self.resolve_note_links(note.body(), cx)
                };
                (note.id(), links)
            })
            .collect();
        self.prepare_note_markdown(cx);
        self.notes.scroll.remeasure();
        let links = &self.notes.links;
        self.notes.pinned.retain(|(id, index)| {
            links
                .get(id)
                .and_then(|note| note.get(*index))
                .is_some_and(|link| link.target.is_some())
        });
        self.notes.explanations = self.index_explanations();
        if let Some(id) = self.notes.active {
            match self.focus_note_by_id(id, cx) {
                Ok(()) | Err(projection::Error::WorkspaceUnavailable) => {}
                Err(_) => {
                    self.leave_note_focus(cx);
                }
            }
        }
    }

    pub(super) fn note_for_focus(&self, id: NoteId) -> Result<&Note, projection::Error> {
        self.settings
            .iter()
            .flat_map(WorkspaceSettings::notes)
            .find(|note| note.id() == id && !note.trashed())
            .ok_or(projection::Error::NoteNotFound)
    }

    pub(super) fn focus_note_by_id(
        &mut self,
        id: NoteId,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), projection::Error> {
        let note = self.note_for_focus(id)?;
        let snapshot = self
            .snapshot
            .as_ref()
            .ok_or(projection::Error::WorkspaceUnavailable)?;
        if let Err(error) = projection::check_revisions(snapshot, note.fragments()) {
            if self.notes.active == Some(id) {
                self.leave_note_focus(cx);
            }
            self.notes.stale_fragments = Some(id);
            cx.notify();
            return Err(error);
        }
        if !note.fragments().is_empty()
            && self
                .prepared_revision
                .is_none_or(|(revision, _)| revision != snapshot.root_revision())
        {
            return Err(projection::Error::WorkspaceUnavailable);
        }
        let files = note
            .files()
            .iter()
            .filter(|file| snapshot.inventory().contains_key(*file))
            .cloned()
            .collect::<BTreeSet<_>>();
        if files.is_empty() {
            return Err(projection::Error::NoFiles);
        }
        let ranges = note
            .fragments()
            .iter()
            .filter(|fragments| files.contains(fragments.file()))
            .map(|fragments| (fragments.file().clone(), fragments.ranges().to_vec()))
            .collect::<BTreeMap<_, _>>();
        self.notes.active = Some(id);
        self.notes.stale_fragments = None;
        self.canvas.update(cx, |canvas, cx| {
            if ranges.is_empty() {
                canvas.set_note_files(Some(files), cx);
            } else {
                canvas.set_note_explanation((files, ranges), cx);
            }
        });
        cx.notify();
        Ok(())
    }

    pub(crate) fn dismiss_note_excerpt(&mut self, cx: &mut Context<'_, Self>) -> bool {
        if self.notes.excerpt.take().is_none() {
            return false;
        }
        cx.notify();
        true
    }

    pub(crate) fn leave_note_focus(&mut self, cx: &mut Context<'_, Self>) -> bool {
        if self.notes.active.take().is_none() {
            return false;
        }
        self.notes.excerpt = None;
        self.canvas
            .update(cx, |canvas, cx| canvas.set_note_files(None, cx));
        cx.notify();
        true
    }

    pub(super) fn note_links(&self, id: NoteId) -> &[Link] {
        self.notes.links.get(&id).map_or(&[], Vec::as_slice)
    }

    fn note_target(&self, key: (NoteId, usize)) -> Result<&Target, String> {
        self.note_links(key.0)
            .get(key.1)
            .and_then(|link| link.target.as_ref())
            .ok_or_else(|| "Target is no longer available".to_owned())
    }

    pub(super) fn note_action(
        &mut self,
        action: NoteAction,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), String> {
        match action {
            NoteAction::Focus(id) => self.toggle_note_focus(id, cx),
            NoteAction::ClearLinks(id) => {
                self.notes.clear_links(id);
                Ok(())
            }
            NoteAction::SelectLinks(id) => {
                let links = self.notes.links.get(&id).into_iter().flatten();
                self.notes.pinned.extend(
                    links
                        .enumerate()
                        .filter_map(|(index, link)| link.target.as_ref().map(|_| (id, index))),
                );
                Ok(())
            }
            NoteAction::Follow(id, index) => self.follow_note_target((id, index, false), cx),
            NoteAction::Pin(key) => {
                self.note_target(key)?;
                self.notes.toggle_pin(key);
                Ok(())
            }
            NoteAction::FollowAndPin(key) => {
                self.follow_note_target((key.0, key.1, false), cx)?;
                self.notes.toggle_pin(key);
                Ok(())
            }
            NoteAction::Fit(id, index) => self.follow_note_target((id, index, true), cx),
            NoteAction::Hover(id, index, enabled) => self.hover_note_link((id, index), enabled),
            action => self.note_panel_action(action, cx),
        }?;
        cx.notify();
        Ok(())
    }

    fn toggle_note_focus(&mut self, id: NoteId, cx: &mut Context<'_, Self>) -> Result<(), String> {
        if self.notes.active == Some(id) {
            self.leave_note_focus(cx);
            return Ok(());
        }
        match self.focus_note_by_id(id, cx) {
            Ok(()) | Err(projection::Error::Stale) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn hover_note_link(&mut self, key: (NoteId, usize), enabled: bool) -> Result<(), String> {
        if enabled {
            self.note_target(key)?;
            self.notes.hovered = Some(key);
        } else if self.notes.hovered == Some(key) {
            self.notes.hovered = self.notes.link_focus;
        }
        Ok(())
    }

    fn note_panel_action(
        &mut self,
        action: NoteAction,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), String> {
        match action {
            NoteAction::Close => {
                self.notes.open = false;
                self.notes.reset_panel_selection();
            }
            NoteAction::Filter(filter) => {
                self.notes.set_filter(filter);
                self.notes.reset_panel_selection();
            }
            NoteAction::Collapse(id) => self.notes.toggle_collapsed(id),
            NoteAction::CollapseAll(collapse) => {
                self.notes.collapse_all(collapse, self.settings.as_ref());
            }
            NoteAction::Highlights(enabled) => {
                let settings = self.settings.as_mut().ok_or("Open a folder first")?;
                let display = settings.filters_mut().display_mut();
                if enabled {
                    display.deactivate(HIDE_HIGHLIGHTS);
                } else {
                    display.activate(HIDE_HIGHLIGHTS);
                }
                self.notes.excerpt = None;
                self.view_state_changed(cx);
            }
            mutation => {
                self.edit_notes((mutation, NoteSource::Human), cx)?;
            }
        }
        Ok(())
    }

    pub(super) fn edit_notes(
        &mut self,
        (action, author): (NoteAction, NoteSource),
        cx: &mut Context<'_, Self>,
    ) -> Result<Option<NoteId>, String> {
        self.edit_notes_with_files((action, author, None), cx)
    }

    pub(super) fn edit_notes_with_files(
        &mut self,
        (action, author, files): (NoteAction, NoteSource, Option<projection::Files>),
        cx: &mut Context<'_, Self>,
    ) -> Result<Option<NoteId>, String> {
        let mut settings = self.settings.clone().ok_or("Open a folder first")?;
        let result = apply_note_edit(&mut settings, action, author)?;
        let replaced_files = files.is_some();
        if let (Some(id), Some(files)) = (result, files) {
            settings
                .set_note_projection(id, files)
                .map_err(|e| e.to_string())?;
        }
        self.runtime.persist(settings.clone())?;
        self.last_persisted = Some(settings.clone());
        self.settings = Some(settings);
        if replaced_files && self.notes.stale_fragments == result {
            self.notes.stale_fragments = None;
        }
        if let Some(id) = result {
            self.notes.markdown.remove(&id);
            self.notes.clear_links(id);
        }
        self.refresh_note_links(cx);
        if let Some(id) = result {
            self.notes.open = true;
            self.notes.set_filter(NoteFilter::All);
            self.notes.collapsed.remove(&id);
        }
        cx.notify();
        Ok(result)
    }
}

fn apply_note_edit(
    settings: &mut WorkspaceSettings,
    action: NoteAction,
    author: NoteSource,
) -> Result<Option<NoteId>, String> {
    match action {
        NoteAction::Add(title, body) => settings.add_note(author, (title, body)).map(Some),
        NoteAction::Update(id, title, body) => {
            check_note_author(settings, id, &author)?;
            settings.update_note(id, (title, body)).map(|()| Some(id))
        }
        NoteAction::Trash(id) => settings.trash_note(id).map(|()| None),
        NoteAction::Restore(id) => settings.restore_note(id).map(|()| Some(id)),
        NoteAction::TrashAll => {
            settings.trash_all_notes();
            Ok(None)
        }
        _ => return Err("Invalid note action".into()),
    }
    .map_err(|e| e.to_string())
}

fn check_note_author(
    settings: &WorkspaceSettings,
    id: NoteId,
    author: &NoteSource,
) -> Result<(), String> {
    let note = settings
        .notes()
        .iter()
        .find(|note| note.id() == id && !note.trashed())
        .ok_or("Note not found")?;
    if matches!(author, NoteSource::Agent(_)) && note.source() != author {
        return Err("Not the note author".into());
    }
    Ok(())
}
