use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use codeview_graph::{ByteSize, FileGraph, GraphDelta};
use codeview_model::{DependencyRecord, FileId};
use codeview_source::{SourceChange, SourceFile, SourceSnapshot};

#[derive(Debug, Default)]
pub(crate) struct WorkspaceDelta {
    pub(crate) graph: GraphDelta,
    pub(crate) files: BTreeMap<FileId, Option<Arc<FileGraph>>>,
}

impl WorkspaceDelta {
    fn set_file(&mut self, file: FileId, content: FileGraph) {
        self.graph.set_file(file.clone(), content.clone());
        self.files.insert(file, Some(Arc::new(content)));
    }

    fn remove_file(&mut self, file: FileId) {
        self.graph.remove_file(file.clone());
        self.files.insert(file, None);
    }
}

pub(crate) fn changed_files(changes: &[SourceChange]) -> BTreeSet<FileId> {
    changes.iter().map(|change| change.file().clone()).collect()
}

pub(crate) fn metadata_delta(
    snapshot: &SourceSnapshot,
    changes: &[SourceChange],
) -> WorkspaceDelta {
    let mut delta = WorkspaceDelta::default();
    for change in changes {
        match snapshot.get(change.file().path()) {
            Some(source) => delta.set_file(
                change.file().clone(),
                FileGraph::new(ByteSize::new(source.metadata().size()), BTreeMap::new()),
            ),
            None => delta.remove_file(change.file().clone()),
        }
    }
    delta
}

pub(crate) fn dependency_delta<'a>(
    snapshot: &SourceSnapshot,
    documents: impl IntoIterator<Item = (&'a FileId, &'a Vec<DependencyRecord>)>,
) -> WorkspaceDelta {
    let mut delta = WorkspaceDelta::default();
    for (id, dependencies) in documents {
        if let Some(source) = snapshot.get(id.path()) {
            delta.set_file(id.clone(), file_graph(source, dependencies));
        }
    }
    delta
}

pub(crate) fn file_graph(source: &SourceFile, dependencies: &[DependencyRecord]) -> FileGraph {
    let mut edges = BTreeMap::new();
    for dependency in dependencies {
        let mut key = dependency.range().start().get();
        while edges.contains_key(&key) {
            key = key.wrapping_add(1);
        }
        edges.insert(key, dependency.clone());
    }
    FileGraph::new(ByteSize::new(source.metadata().size()), edges)
}
