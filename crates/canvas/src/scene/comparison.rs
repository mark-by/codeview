use std::{collections::BTreeMap, sync::Arc};

use codeview_model::FileId;

use crate::canvas::{
    CanvasMode, CanvasScene, DiffMode, DiffOptions, DiffRows, SourceExcerpt,
    card_source::EDIT_WIDTH,
};

type Sources = BTreeMap<FileId, Arc<SourceExcerpt>>;

#[derive(Debug, Default)]
pub(super) struct Comparison {
    pub(super) rows: BTreeMap<FileId, Arc<DiffRows>>,
    pub(super) removed: BTreeMap<FileId, u64>,
    pub(super) visible_sources: Option<Sources>,
    mode: DiffMode,
    expanded: Option<super::ExpandedBodies>,
}

impl Comparison {
    pub(super) fn prepare(
        options: Option<DiffOptions>,
        (sources, deleted): (&Sources, &Sources),
        (folds, previous): (Option<super::ExpandedBodies>, Option<&Self>),
    ) -> Self {
        let Some(options) = options else {
            let mut result = Self::default();
            if let Some(expanded) = &folds {
                let empty = std::collections::BTreeSet::new();
                for (file, source) in sources {
                    // Предыдущая проекция передаётся только для того же снимка исходников.
                    if let Some(prev) = previous
                        && let Some(old) = &prev.expanded
                        && old.get(file) == expanded.get(file)
                    {
                        if let Some(rows) = prev.rows.get(file) {
                            result.rows.insert(file.clone(), Arc::clone(rows));
                        }
                        continue;
                    }
                    if let Some(rows) =
                        DiffRows::folded(source, expanded.get(file).unwrap_or(&empty))
                    {
                        result.rows.insert(file.clone(), Arc::new(rows));
                    }
                }
            }
            result.expanded = folds;
            return result;
        };
        let mut result = Self {
            mode: options.mode,
            ..Self::default()
        };
        if options.mode != DiffMode::Changes && !deleted.is_empty() {
            result.removed = deleted.keys().map(|file| (file.clone(), 0)).collect();
            let mut visible = sources.clone();
            visible.extend(
                deleted
                    .iter()
                    .map(|(id, source)| (id.clone(), Arc::clone(source))),
            );
            result.visible_sources = Some(visible);
        }
        let visible = result.visible_sources.as_ref().unwrap_or(sources);
        result.rows = visible
            .iter()
            .filter_map(|(file, source)| {
                let rows = source.project_diff(file, &options)?;
                Some((file.clone(), Arc::new(rows)))
            })
            .collect();
        result
    }

    pub(super) const fn width(&self) -> u32 {
        match self.mode {
            DiffMode::Changes => EDIT_WIDTH,
            DiffMode::Unified => 1116,
            DiffMode::Split => 2106,
        }
    }
}

impl CanvasScene {
    pub(crate) fn diff_source(&self, file: &FileId) -> Option<&Arc<SourceExcerpt>> {
        if self.visibility.hidden_code.contains(&file.root()) {
            return None;
        }
        self.comparison
            .visible_sources
            .as_ref()
            .unwrap_or(&self.sources)
            .get(file)
    }

    pub(crate) fn diff_rows(&self, file: &FileId) -> Option<&DiffRows> {
        self.diff_layer(file).map(AsRef::as_ref)
    }

    pub(crate) fn diff_layer(&self, file: &FileId) -> Option<&Arc<DiffRows>> {
        if self.mode != CanvasMode::Graph {
            return None;
        }
        self.comparison.rows.get(file)
    }

    pub(crate) fn diff_mode(&self) -> DiffMode {
        self.comparison.mode
    }
}
