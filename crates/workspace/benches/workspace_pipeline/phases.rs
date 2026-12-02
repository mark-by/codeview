use std::{
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use codeview_model::RelativePath;
use codeview_persistence::AppDirectories;
use codeview_workspace::{RevisionSnapshot, WorkspaceCoordinator};

use crate::{
    BenchResult,
    audit::validate_graph,
    fixture::Scale,
    metrics::{Measurement, Metrics},
};

pub(super) struct Benchmark<'a> {
    pub(super) root: &'a Path,
    pub(super) directories: &'a AppDirectories,
    pub(super) scale: Scale,
    pub(super) workspace_files: usize,
    pub(super) limit: Duration,
    pub(super) metrics: &'a mut Metrics,
}

#[derive(Clone, Copy)]
struct CacheExpectation {
    label: &'static str,
    loaded: usize,
    stored: usize,
}

impl Benchmark<'_> {
    pub(super) async fn execute(mut self) -> BenchResult<()> {
        let (cold, cold_snapshot) = self
            .open_and_measure(CacheExpectation {
                label: "cold",
                loaded: 0,
                stored: self.scale.files,
            })
            .await?;
        cold.shutdown().await?;
        drop(cold_snapshot);

        let (cached, cached_snapshot) = self
            .open_and_measure(CacheExpectation {
                label: "cached",
                loaded: self.scale.files,
                stored: self.scale.files,
            })
            .await?;
        self.incremental(&cached, &cached_snapshot).await?;
        cached.shutdown().await?;
        Ok(())
    }

    async fn open_and_measure(
        &mut self,
        cache: CacheExpectation,
    ) -> BenchResult<(WorkspaceCoordinator, Arc<RevisionSnapshot>)> {
        let label = cache.label;
        let started = Instant::now();
        let coordinator = WorkspaceCoordinator::open(self.root, self.directories).await?;
        let metadata = wait_for_metadata(&coordinator, self.workspace_files, self.limit).await?;
        self.metrics.record(Measurement {
            phase: &format!("{label}_metadata_first"),
            elapsed: started.elapsed(),
            snapshot: &metadata,
            local_edges: None,
        })?;
        drop(metadata);
        let snapshot = wait_for_terminal(&coordinator, label, self.limit).await?;
        let elapsed = started.elapsed();
        let local_edges = validate_graph(&snapshot, label, self.scale, self.workspace_files)?;
        validate_cache(&snapshot, cache)?;
        self.metrics.record(Measurement {
            phase: &format!("{label}_full"),
            elapsed,
            snapshot: &snapshot,
            local_edges: Some(local_edges),
        })?;
        Ok((coordinator, snapshot))
    }

    async fn incremental(
        &mut self,
        coordinator: &WorkspaceCoordinator,
        before: &RevisionSnapshot,
    ) -> BenchResult<()> {
        let relative = "src/js/file_00000.js";
        let started = Instant::now();
        replace_last_line(&self.root.join(relative))?;
        coordinator
            .reconcile_paths(&[RelativePath::new(relative)?])
            .await?;
        let snapshot = wait_for_terminal(coordinator, "incremental", self.limit).await?;
        let elapsed = started.elapsed();
        if snapshot.root_revision() <= before.root_revision() {
            return Err(crate::invalid(
                "incremental update не продвинул root revision",
            ));
        }
        let local_edges =
            validate_graph(&snapshot, "incremental", self.scale, self.workspace_files)?;
        self.metrics.record(Measurement {
            phase: "incremental",
            elapsed,
            snapshot: &snapshot,
            local_edges: Some(local_edges),
        })?;
        Ok(())
    }
}

async fn wait_for_metadata(
    coordinator: &WorkspaceCoordinator,
    files: usize,
    limit: Duration,
) -> BenchResult<Arc<RevisionSnapshot>> {
    let mut snapshots = coordinator.subscribe();
    let wait = async {
        loop {
            let snapshot = snapshots.borrow_and_update().clone();
            if snapshot.source().len() == files
                && snapshot.graph().files().len() == files
                && snapshot.tree_map().rects().len() >= files
            {
                return Ok::<_, Box<dyn std::error::Error>>(snapshot);
            }
            snapshots.changed().await?;
        }
    };
    let result = tokio::time::timeout(limit, wait).await;
    if let Ok(result) = result {
        Ok(result?)
    } else {
        let _cancelled = coordinator.cancel_current();
        Err(timeout("cold/cached metadata-first", limit))
    }
}

async fn wait_for_terminal(
    coordinator: &WorkspaceCoordinator,
    phase: &str,
    limit: Duration,
) -> BenchResult<Arc<RevisionSnapshot>> {
    let result = tokio::time::timeout(limit, coordinator.wait_for_idle()).await;
    if let Ok(result) = result {
        Ok(result?)
    } else {
        let _cancelled = coordinator.cancel_current();
        Err(timeout(phase, limit))
    }
}

fn validate_cache(snapshot: &RevisionSnapshot, cache: CacheExpectation) -> BenchResult<()> {
    let label = cache.label;
    let report = snapshot.cache_report();
    if report.loaded() != cache.loaded || report.stored() != cache.stored {
        return Err(crate::invalid(format!(
            "{label}: cache loaded={}, stored={}, expected loaded={}, stored={}",
            report.loaded(),
            report.stored(),
            cache.loaded,
            cache.stored
        )));
    }
    Ok(())
}

fn replace_last_line(path: &Path) -> BenchResult<()> {
    let content = fs::read_to_string(path)?;
    let mut lines: Vec<_> = content.lines().map(str::to_owned).collect();
    let last = lines
        .last_mut()
        .ok_or_else(|| crate::invalid("incremental fixture пуст"))?;
    "// incremental update".clone_into(last);
    let mut updated = lines.join("\n");
    updated.push('\n');
    fs::write(path, updated)?;
    Ok(())
}

fn timeout(phase: &str, limit: Duration) -> Box<dyn std::error::Error> {
    crate::invalid(format!("{phase}: timeout после {} секунд", limit.as_secs()))
}
