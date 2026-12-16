use std::{
    collections::{BTreeMap, BTreeSet, HashSet, VecDeque},
    sync::Arc,
};

use codeview_graph::NodeId;
use codeview_model::FileId;
use parking_lot::Mutex;
use smallvec::SmallVec;

use super::{EdgeCoverage, EdgeGeometry, IndexedEdges};
use crate::canvas::{DisplayFilters, Selection, selection::EdgeSelection};

pub(in crate::canvas) enum Routes<'a> {
    Hidden,
    Overview(&'a Selection),
    Focused {
        positions: Arc<HashSet<usize>>,
        coverage: EdgeCoverage,
    },
}

#[derive(Debug, Default)]
pub(super) struct Connections {
    incident: BTreeMap<NodeId, SmallVec<[usize; 2]>>,
    last: Mutex<Option<Traversal>>,
}

#[derive(Debug)]
struct Traversal {
    files: BTreeSet<FileId>,
    incoming: bool,
    outgoing: bool,
    depth: usize,
    positions: Arc<HashSet<usize>>,
}

enum Direction {
    Incoming,
    Outgoing,
}

impl Connections {
    pub(super) fn new(edges: &[EdgeGeometry]) -> Self {
        let mut index = Self::default();
        for (position, edge) in edges.iter().enumerate() {
            for (id, _) in edge.row_endpoints() {
                index.incident.entry(id.clone()).or_default().push(position);
            }
        }
        index
    }
}

impl IndexedEdges {
    pub(crate) fn routes<'a>(
        &self,
        selection: &'a Selection,
        display: &DisplayFilters,
    ) -> Routes<'a> {
        if !display.dependencies_visible()
            || display.only_selected_paths()
            || !(display.incoming() || display.outgoing())
        {
            return Routes::Hidden;
        }
        match selection.for_edges() {
            EdgeSelection::Overview(selection) => Routes::Overview(selection),
            EdgeSelection::Files(files) => Routes::Focused {
                positions: self.focused_routes(files, display),
                coverage: if display.highlight_selected_connections() {
                    EdgeCoverage::SelectedFile
                } else {
                    EdgeCoverage::Sampled([1.0; 5])
                },
            },
        }
    }

    fn focused_routes(
        &self,
        files: &BTreeSet<FileId>,
        display: &DisplayFilters,
    ) -> Arc<HashSet<usize>> {
        let incoming = display.incoming();
        let outgoing = display.outgoing();
        let depth = display.depth();
        if let Some(last) = self.connections.last.lock().as_ref()
            && last.depth == depth
            && last.incoming == incoming
            && last.outgoing == outgoing
            && &last.files == files
        {
            return Arc::clone(&last.positions);
        }

        let mut positions = HashSet::new();
        let roots: Vec<_> = files.iter().cloned().map(NodeId::File).collect();
        // Направления не смешиваем: общий сосед не разрешает поворот на встречное ребро.
        let mut walk = |direction| {
            let mut queue: VecDeque<_> = roots.iter().map(|root| (root, depth)).collect();
            let mut visited: BTreeSet<_> = roots.iter().collect();
            while let Some((node, remaining)) = queue.pop_front() {
                let Some(incident) = self.connections.incident.get(node) else {
                    continue;
                };
                for &position in incident {
                    let Some(edge) = self.edges.get(position) else {
                        continue;
                    };
                    let [(source, _), (target, _)] = edge.row_endpoints();
                    let (from, next) = match direction {
                        Direction::Incoming => (target, source),
                        Direction::Outgoing => (source, target),
                    };
                    if from == node {
                        positions.insert(position);
                        if remaining > 1 && visited.insert(next) {
                            queue.push_back((next, remaining.saturating_sub(1)));
                        }
                    }
                }
            }
        };
        if incoming {
            walk(Direction::Incoming);
        }
        if outgoing {
            walk(Direction::Outgoing);
        }
        let positions = Arc::new(positions);
        *self.connections.last.lock() = Some(Traversal {
            files: files.clone(),
            incoming,
            outgoing,
            depth,
            positions: Arc::clone(&positions),
        });
        positions
    }

    pub(crate) fn selected_dependency_rows<'a>(
        &'a self,
        positions: &'a HashSet<usize>,
    ) -> impl Iterator<Item = (&'a NodeId, Option<usize>)> + 'a {
        positions
            .iter()
            .filter_map(|&position| self.edges.get(position))
            .flat_map(EdgeGeometry::row_endpoints)
    }
}
