use std::{collections::BTreeMap, sync::Arc};

use codeview_model::FileId;

use crate::canvas::{
    CanvasMode, CanvasScene, DiffMode, DiffOptions, DiffRows, SourceExcerpt,
    card_source::EDIT_WIDTH, diff::explanation::Explanation,
};

#[cfg(test)]
mod tests;

type Sources = BTreeMap<FileId, Arc<SourceExcerpt>>;

#[derive(Debug, Default)]
pub(super) struct Comparison {
    pub(super) rows: BTreeMap<FileId, Arc<DiffRows>>,
    pub(super) removed: BTreeMap<FileId, u64>,
    pub(super) visible_sources: Option<Sources>,
    explanation: Option<Arc<Explanation>>,
    options: Option<DiffOptions>,
    expanded: Option<super::ExpandedBodies>,
}

#[derive(Clone, Debug)]
pub(super) struct PreviousComparison {
    comparison: Arc<Comparison>,
    sources: Arc<Sources>,
}

impl PreviousComparison {
    pub(super) fn new(scene: &CanvasScene) -> Self {
        Self {
            comparison: Arc::clone(&scene.comparison),
            sources: Arc::clone(&scene.sources),
        }
    }

    fn source(&self, file: &FileId) -> Option<&Arc<SourceExcerpt>> {
        self.comparison
            .visible_sources
            .as_ref()
            .unwrap_or(&self.sources)
            .get(file)
    }
}

impl Comparison {
    pub(super) fn explain(
        explanation: Arc<Explanation>,
        sources: &Sources,
        previous: Option<&PreviousComparison>,
    ) -> Self {
        let rows = explanation
            .ranges()
            .keys()
            .filter_map(|file| {
                let source = sources.get(file)?;
                let reusable = previous.and_then(|prev| {
                    let old = prev.comparison.explanation.as_ref()?;
                    (explanation.same_rows_for(old, file)
                        && Arc::ptr_eq(prev.source(file)?, source))
                    .then(|| prev.comparison.rows.get(file))
                    .flatten()
                });
                let rows = match reusable {
                    Some(rows) => Arc::clone(rows),
                    None => Arc::new(explanation.project(file, source)?),
                };
                Some((file.clone(), rows))
            })
            .collect();
        Self {
            rows,
            explanation: Some(explanation),
            ..Self::default()
        }
    }

    pub(super) fn prepare(
        options: Option<DiffOptions>,
        (sources, deleted): (&Sources, &Sources),
        (folds, previous): (Option<super::ExpandedBodies>, Option<&PreviousComparison>),
    ) -> Self {
        let Some(options) = options else {
            let mut result = Self::default();
            if let Some(expanded) = &folds {
                let empty = std::collections::BTreeSet::new();
                for (file, source) in sources {
                    if let Some(prev) = previous
                        && let Some(old) = &prev.comparison.expanded
                        && old.get(file) == expanded.get(file)
                        && prev
                            .source(file)
                            .is_some_and(|old| Arc::ptr_eq(old, source))
                    {
                        if let Some(rows) = prev.comparison.rows.get(file) {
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
        let mut result = Self::default();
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
                let rows = project_file((file, source), &options, previous)?;
                Some((file.clone(), rows))
            })
            .collect();
        result.options = Some(options);
        result
    }

    const fn mode(&self) -> DiffMode {
        match &self.options {
            Some(options) => options.mode,
            None => DiffMode::Changes,
        }
    }

    pub(super) const fn width(&self) -> u32 {
        match self.mode() {
            DiffMode::Changes => EDIT_WIDTH,
            DiffMode::Unified => 1116,
            DiffMode::Split => 2106,
        }
    }
}

fn project_file(
    (file, source): (&FileId, &Arc<SourceExcerpt>),
    options: &DiffOptions,
    previous: Option<&PreviousComparison>,
) -> Option<Arc<DiffRows>> {
    let previous = previous.and_then(|previous| {
        Some((
            previous.comparison.options.as_ref()?,
            previous.source(file)?,
            previous.comparison.rows.get(file)?,
        ))
    });
    if let Some((old_options, old_source, rows)) = previous
        && Arc::ptr_eq(old_source, source)
        && options.same_rows_for(old_options, file)
    {
        return Some(Arc::clone(rows));
    }
    let old_base = previous.map(|(_, source, rows)| (source.as_ref(), rows.as_ref()));
    source
        .project_diff_reusing_base((file, options), old_base)
        .map(Arc::new)
}

impl CanvasScene {
    pub(in crate::canvas) fn explanation(&self) -> Option<&Explanation> {
        self.comparison.explanation.as_deref()
    }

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
        self.comparison.mode()
    }
}
