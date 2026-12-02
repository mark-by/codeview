use std::collections::{BTreeMap, BTreeSet};

use codeview_analysis::{AnalysisDelta, ProjectUpdate};
use codeview_model::{DependencyRecord, FileId};
use codeview_persistence::DerivedCache;
use codeview_source::SourceChange;

use crate::cache::{CacheContext, CacheOutcome};
use crate::graph::{changed_files, dependency_delta, metadata_delta};
use crate::{
    CacheReport, LiveWorkspace, OperationControl, OperationProgress, OperationStage, PipelineKind,
    PipelineRequest, ProgressCount, SnapshotState, WorkspaceError, WorkspaceFailure,
    WorkspaceFailureKind, WorkspaceStatus, analysis,
};

#[derive(Debug)]
pub(crate) struct Engine {
    pub(crate) live: LiveWorkspace,
    cache: DerivedCache,
    pending_policy: Option<bool>,
}

struct PipelineContext {
    request: PipelineRequest,
    failures: Vec<WorkspaceFailure>,
    cache_report: CacheReport,
    stored: BTreeMap<FileId, Vec<DependencyRecord>>,
}

impl PipelineContext {
    fn progress(&self, stage: OperationStage, count: ProgressCount) -> OperationProgress {
        OperationProgress::new(self.request.control.id(), stage, count)
    }
}

struct AnalysisBatch {
    changes: Vec<SourceChange>,
    fresh: Vec<AnalysisDelta>,
}

impl Engine {
    pub(crate) const fn new(live: LiveWorkspace, cache: DerivedCache) -> Self {
        Self {
            live,
            cache,
            pending_policy: None,
        }
    }

    pub(crate) fn execute(mut self, request: PipelineRequest) -> Self {
        let mut context = PipelineContext {
            request,
            failures: Vec::new(),
            cache_report: CacheReport::default(),
            stored: BTreeMap::new(),
        };
        let operation = context.request.control.id();
        let progress = context.progress(OperationStage::Scanning, ProgressCount::new(0, 0));
        self.publish(&context, progress);
        let status = match self.run(&mut context) {
            Ok(()) if context.failures.is_empty() => WorkspaceStatus::Ready { operation },
            Ok(()) => WorkspaceStatus::Partial { operation },
            Err(_) if context.request.control.is_cancelled() => {
                WorkspaceStatus::Cancelled { operation }
            }
            Err(error) => {
                context.failures.push(WorkspaceFailure::new(
                    None,
                    WorkspaceFailureKind::Operation,
                    error.to_string(),
                ));
                WorkspaceStatus::Failed { operation }
            }
        };
        let snapshot = self.live.snapshot(SnapshotState {
            status,
            failures: &context.failures,
            cache_report: context.cache_report,
        });
        context.request.publisher.publish(snapshot);
        self
    }

    fn run(&mut self, context: &mut PipelineContext) -> Result<(), WorkspaceError> {
        let scanned = self.scan(context)?;
        self.live.apply_source(&scanned)?;
        let changes = self.live.pending_changes();
        let changed_ids = changed_files(&changes);
        self.live
            .commit(metadata_delta(&self.live.source, &changes))?;
        let progress = context.progress(
            OperationStage::Scanning,
            ProgressCount::new(self.live.source.len(), self.live.source.len()),
        );
        self.publish(context, progress);
        self.restore_cache(context, &changed_ids);
        let fresh = self.analyze(context, &changes)?;
        self.resolve(context, AnalysisBatch { changes, fresh })?;
        self.persist(context);
        check(&context.request.control)?;
        self.live.complete_operation();
        let progress = |count| {
            self.publish(
                context,
                context.progress(OperationStage::Inventory, ProgressCount::new(count, 0)),
            )
        };
        progress(0);
        let inventory = self
            .live
            .tracker
            .refresh_inventory(&self.live.inventory, progress)?;
        check(&context.request.control)?;
        self.live.apply_inventory(inventory)?;
        Ok(())
    }

    fn scan(&mut self, context: &PipelineContext) -> Result<Vec<SourceChange>, WorkspaceError> {
        // Намерение пользователя сохраняется, даже когда следующий Rescan
        // уже отменил операцию до начала её выполнения в очереди writer.
        if let PipelineKind::SetSkipGitignore(enabled) = context.request.kind {
            self.pending_policy = Some(enabled);
        }
        check(&context.request.control)?;
        let generation = self.live.tracker.start_scan()?;
        context.request.control.set_scan(generation.clone());
        let result = if let Some(enabled) = self.pending_policy {
            self.live.tracker.set_skip_gitignore(enabled);
            let result = self.live.tracker.scan(&generation);
            if result.is_ok() {
                self.pending_policy = None;
            }
            result
        } else {
            match &context.request.kind {
                PipelineKind::Scan | PipelineKind::SetSkipGitignore(_) => {
                    self.live.tracker.scan(&generation)
                }
                PipelineKind::Reconcile(paths) => self.live.tracker.reconcile_paths(paths),
                PipelineKind::Watch => self.live.tracker.reconcile_dirty(),
            }
        };
        result.map_err(|error| {
            if context.request.control.is_cancelled() {
                WorkspaceError::Cancelled(context.request.control.id())
            } else {
                WorkspaceError::Source(error)
            }
        })
    }

    fn restore_cache(&mut self, context: &mut PipelineContext, changed: &BTreeSet<FileId>) {
        let supported: BTreeSet<_> = changed
            .iter()
            .filter(|id| {
                self.live.source.get(id.path()).is_some_and(|source| {
                    analysis::language(id.path().as_str()).is_some()
                        && source.metadata().id() == *id
                })
            })
            .cloned()
            .collect();
        let cache = CacheContext::new(&self.cache, &self.live.source);
        let cached = cache.load(
            &supported,
            &mut CacheOutcome {
                report: &mut context.cache_report,
                failures: &mut context.failures,
            },
        );
        if cached.is_empty() {
            return;
        }
        let delta = dependency_delta(&self.live.source, cached.iter());
        if let Err(error) = self.live.commit(delta) {
            context.failures.push(WorkspaceFailure::new(
                None,
                WorkspaceFailureKind::Projection,
                error.to_string(),
            ));
        }
    }

    fn analyze(
        &mut self,
        context: &mut PipelineContext,
        changes: &[SourceChange],
    ) -> Result<Vec<AnalysisDelta>, WorkspaceError> {
        let mut fresh = Vec::new();
        for (completed, change) in changes.iter().enumerate() {
            check(&context.request.control)?;
            let id = change.file();
            self.live.deltas.remove(id);
            self.live.resolutions.remove(id);
            if let Some(source) = self.live.source.get(id.path()) {
                if analysis::language(id.path().as_str()).is_some() {
                    match analysis::analyze(&mut self.live.analyzer, source) {
                        Ok(delta) => {
                            context
                                .failures
                                .extend(analysis::extraction_failures(&delta));
                            fresh.push(delta);
                        }
                        Err(error) => context.failures.push(error),
                    }
                }
            }
            let progress = context.progress(
                OperationStage::Analyzing,
                ProgressCount::new(completed.saturating_add(1), changes.len()),
            );
            self.publish(context, progress);
        }
        Ok(fresh)
    }

    fn resolve(
        &mut self,
        context: &mut PipelineContext,
        batch: AnalysisBatch,
    ) -> Result<(), WorkspaceError> {
        check(&context.request.control)?;
        let AnalysisBatch { changes, fresh } = batch;
        let affected =
            self.live
                .index
                .update(ProjectUpdate::new(&self.live.source, &changes, &fresh));
        for delta in fresh {
            self.live.deltas.insert(delta.file().clone(), delta);
        }
        let mut pending = changed_files(&changes);
        pending.extend(
            self.live
                .resolutions
                .iter()
                .filter(|(_, resolution)| resolution.is_affected_by(&affected))
                .map(|(id, _)| id.clone()),
        );
        let mut resolved = BTreeMap::new();
        for id in &pending {
            check(&context.request.control)?;
            let next = self
                .live
                .deltas
                .get(id)
                .and_then(|delta| self.live.index.resolve(delta));
            if let Some(resolution) = next {
                resolved.insert(id.clone(), resolution.dependencies().to_vec());
                self.live.resolutions.insert(id.clone(), resolution);
            } else {
                self.live.resolutions.remove(id);
            }
        }
        self.live
            .commit(dependency_delta(&self.live.source, resolved.iter()))?;
        context.stored = resolved;
        let progress = context.progress(
            OperationStage::Resolving,
            ProgressCount::new(pending.len(), pending.len()),
        );
        self.publish(context, progress);
        Ok(())
    }

    fn persist(&self, context: &mut PipelineContext) {
        let total = context.stored.len();
        let cache = CacheContext::new(&self.cache, &self.live.source);
        cache.store(
            &context.stored,
            &mut CacheOutcome {
                report: &mut context.cache_report,
                failures: &mut context.failures,
            },
        );
        let progress =
            context.progress(OperationStage::Persisting, ProgressCount::new(total, total));
        self.publish(context, progress);
    }

    fn publish(&self, context: &PipelineContext, progress: OperationProgress) {
        let snapshot = self.live.snapshot(SnapshotState {
            status: WorkspaceStatus::Loading(progress),
            failures: &context.failures,
            cache_report: context.cache_report,
        });
        context.request.publisher.publish(snapshot);
    }
}

fn check(control: &OperationControl) -> Result<(), WorkspaceError> {
    if control.is_cancelled() {
        Err(WorkspaceError::Cancelled(control.id()))
    } else {
        Ok(())
    }
}
