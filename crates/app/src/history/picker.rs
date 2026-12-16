use gpui_kit::component::{
    input::{InputEvent, InputState},
    popover::PopoverState,
};
use gpui_kit::{AppContext, Context, Entity, Focusable, Subscription, WeakEntity, Window};

use super::{CodeView, Commit, HistoryAction, git};
use git::picker::Branch;

mod menu;

#[derive(Clone, Copy)]
enum Kind {
    Branch,
    Commit,
}

#[derive(Clone)]
enum Choice {
    Branch(Branch),
    Commit(Commit),
}

pub(super) struct Picker {
    kind: Kind,
    input: Entity<InputState>,
    _subscription: Subscription,
    choices: Vec<Choice>,
    more: bool,
}

impl CodeView {
    fn open_picker(
        &mut self,
        (kind, popup): (Kind, WeakEntity<PopoverState>),
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        let Some(root) = self.history_project() else {
            return;
        };
        self.history.root = Some(root);
        let placeholder = match kind {
            Kind::Branch => "Find branch…",
            Kind::Commit => "Find hash or message…",
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                move |view, _, event, window, cx| match event {
                    InputEvent::Change => view.search_revisions(false, cx),
                    InputEvent::PressEnter { .. } if !view.history.busy => {
                        if let Some(first) = view
                            .history
                            .picker
                            .as_ref()
                            .and_then(|p| p.choices.first())
                            .cloned()
                        {
                            view.pick_revision((first, &popup), (window, cx));
                        }
                    }
                    InputEvent::Focus | InputEvent::Blur | InputEvent::PressEnter { .. } => {}
                },
            );
        input.read(cx).focus_handle(cx).focus(window, cx);
        self.history.picker = Some(Picker {
            kind,
            input,
            _subscription: subscription,
            choices: Vec::new(),
            more: false,
        });
        self.search_revisions(false, cx);
    }

    fn search_revisions(&mut self, more: bool, cx: &mut Context<'_, Self>) {
        let Some(root) = self.history_root() else {
            return;
        };
        let Some(picker) = &mut self.history.picker else {
            return;
        };
        if !more {
            picker.choices.clear();
            picker.more = false;
        }
        let query = picker.input.read(cx).value().trim().to_lowercase();
        let skip = picker.choices.len();
        let kind = picker.kind;
        self.history.busy = true;
        self.history.error = None;
        self.history.task = Some(cx.spawn(async move |owner, cx| {
            let result = cx
                .background_spawn(async move {
                    let choices: Vec<_> = match kind {
                        Kind::Branch => git::picker::branches(&root)?
                            .into_iter()
                            .filter(|branch| branch.name().to_lowercase().contains(&query))
                            .skip(skip)
                            .take(git::PAGE_SIZE + 1)
                            .map(Choice::Branch)
                            .collect(),
                        Kind::Commit => git::picker::commits(&root, &query, skip)?
                            .into_iter()
                            .map(Choice::Commit)
                            .collect(),
                    };
                    Ok::<_, anyhow::Error>(choices)
                })
                .await;
            if let Err(error) = owner.update(cx, |view, cx| {
                view.history.busy = false;
                let Some(picker) = &mut view.history.picker else {
                    return;
                };
                match result {
                    Ok(mut choices) => {
                        picker.more = choices.len() > git::PAGE_SIZE;
                        choices.truncate(git::PAGE_SIZE);
                        picker.choices.extend(choices);
                    }
                    Err(error) => view.history.error = Some(error.to_string()),
                }
                cx.notify();
            }) {
                tracing::debug!(%error, "Окно закрыто до завершения поиска ревизий");
            }
        }));
        cx.notify();
    }

    fn close_picker(&mut self) {
        if self.history.picker.take().is_some() {
            self.history.task = None;
            self.history.busy = false;
        }
    }

    fn pick_revision(
        &mut self,
        (choice, popup): (Choice, &WeakEntity<PopoverState>),
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        self.close_picker();
        if let Some(popup) = popup.upgrade() {
            popup.update(cx, |state, cx| state.dismiss(window, cx));
        }
        match choice {
            Choice::Branch(branch) => {
                if self.history.comparison.is_some() {
                    self.history_action(HistoryAction::Exit, cx);
                }
                self.history.live_branch = Some(branch);
                self.prepared_revision = None;
                self.subscribe_roots(cx);
            }
            Choice::Commit(commit) => {
                self.start_comparison(super::comparison::Selection::Commit(commit), cx);
            }
        }
        cx.notify();
    }
}
