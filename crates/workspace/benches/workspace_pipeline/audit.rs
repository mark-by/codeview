use std::collections::BTreeSet;

use codeview_model::{DependencyTarget, RelativePath};
use codeview_workspace::{RevisionSnapshot, WorkspaceStatus};

use super::{BenchResult, fixture::dependency_target, invalid, phases::Benchmark};

pub(super) fn validate_graph(
    snapshot: &RevisionSnapshot,
    label: &str,
    benchmark: &Benchmark<'_>,
) -> BenchResult<usize> {
    let scale = benchmark.scale;
    let workspace_files = benchmark.workspace_files;
    if !matches!(snapshot.status(), WorkspaceStatus::Ready { .. }) {
        return Err(invalid(format!(
            "{label}: операция не завершилась Ready; failures={}",
            snapshot.failures().len()
        )));
    }
    let files = snapshot.graph().files();
    if snapshot.source().len() != workspace_files || files.len() != workspace_files {
        return Err(invalid(format!(
            "{label}: source_snapshot_entries={}, graph_files={}, expected={workspace_files}",
            snapshot.source().len(),
            files.len()
        )));
    }
    let mut edges = 0_usize;
    for (language, count) in scale.groups() {
        for index in 0..count {
            let path = RelativePath::new(&language.relative_path(index))?;
            let source = snapshot
                .source()
                .get(&path)
                .ok_or_else(|| invalid(format!("{label}: нет исходника {path}")))?;
            let id = source.metadata().id();
            let file = files
                .get(id)
                .ok_or_else(|| invalid(format!("{label}: нет узла {path}")))?;

            let expected = (0..scale.edges_per_file)
                .map(|edge| {
                    let target = dependency_target(index, edge, count)?;
                    Ok(RelativePath::new(&language.relative_path(target))?)
                })
                .collect::<BenchResult<BTreeSet<_>>>()?;
            let mut actual = BTreeSet::new();
            for record in file.edges().values() {
                if let DependencyTarget::Resolved(target) = record.target()
                    && record.source() == id
                    && target != id
                    && files.contains_key(target)
                {
                    actual.insert(target.path());
                }
            }
            if !actual.iter().copied().eq(expected.iter()) {
                return Err(invalid(format!(
                    "{label}: {path}: distinct local targets={actual:?}, expected={expected:?}"
                )));
            }
            edges = edges
                .checked_add(actual.len())
                .ok_or_else(|| invalid("Переполнение счётчика связей"))?;
        }
    }
    if edges != scale.expected_total(scale.edges_per_file)? {
        return Err(invalid(format!(
            "{label}: unexpected local edge count {edges}"
        )));
    }
    Ok(edges)
}
