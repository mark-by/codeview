use std::collections::{BTreeMap, BTreeSet};

use codeview_graph::{ByteSize, FileGraph, GraphDelta};
use codeview_model::{DependencyRecord, FileId};
use codeview_source::{SourceChange, SourceFile, SourceSnapshot};

#[derive(Debug, Default)]
pub(super) struct WorkspaceDelta {
    pub(crate) graph: GraphDelta,
    pub(crate) files: Vec<FileId>,
}

impl WorkspaceDelta {
    pub(super) fn set_dependencies(
        &mut self,
        source: &SourceFile,
        dependencies: Vec<DependencyRecord>,
    ) {
        let file = source.metadata().id().clone();
        self.set_file(file, file_graph(source, dependencies));
    }

    fn set_file(&mut self, file: FileId, content: FileGraph) {
        self.graph.set_file(file.clone(), content);
        self.files.push(file);
    }

    fn remove_file(&mut self, file: FileId) {
        self.graph.remove_file(file.clone());
        self.files.push(file);
    }
}

pub(super) fn changed_files(changes: &[SourceChange]) -> BTreeSet<FileId> {
    changes.iter().map(|change| change.file().clone()).collect()
}

pub(super) fn metadata_delta(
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

pub(super) fn file_graph(source: &SourceFile, dependencies: Vec<DependencyRecord>) -> FileGraph {
    let mut edges = BTreeMap::new();
    for dependency in dependencies {
        let mut key = dependency.range().start().get();
        while edges.contains_key(&key) {
            key = key.wrapping_add(1);
        }
        edges.insert(key, dependency);
    }
    FileGraph::new(ByteSize::new(source.metadata().size()), edges)
}
