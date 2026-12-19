use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

use codeview_model::{RelativePath, RootId};
use ignore::IncrementalIgnore;
use parking_lot::Mutex;
use tokio_util::sync::CancellationToken;

mod inventory;
mod scan;
mod state;
mod watcher;

use crate::{IndexingRules, ScanGeneration, SourceChange, SourceError, SourceSnapshot};
use scan::check_cancelled;
use state::{TrackerState, apply_directory, apply_file, remove_scope, replace_files};
use watcher::{DirtyBatch, DirtyQueue, RootWatcher, is_ignore_file};

struct ReconcileContext<'a> {
    scan: scan::ScanContext<'a>,
    matcher: IncrementalIgnore,
}

/// Readonly source root с watcher, поколениями scan и incremental snapshot.
#[derive(Debug)]
pub struct SourceTracker {
    root_id: RootId,
    root: PathBuf,
    state: Mutex<TrackerState>,
    operation: Mutex<()>,
    rules: IndexingRules,
    inventory_dirty: Mutex<DirtyBatch>,
    dirty: DirtyQueue,
    _watcher: RootWatcher,
}

impl SourceTracker {
    /// Канонизирует корень и запускает recursive watcher до первого scan.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку root filesystem или регистрации watcher.
    pub fn new(root_id: RootId, root: &Path) -> Result<Self, SourceError> {
        let canonical = fs::canonicalize(root).map_err(|source| SourceError::Root {
            path: root.to_path_buf(),
            source,
        })?;
        let metadata = fs::metadata(&canonical).map_err(|source| SourceError::Root {
            path: canonical.clone(),
            source,
        })?;
        if !metadata.is_dir() {
            return Err(SourceError::NotDirectory(canonical));
        }
        let dirty = DirtyQueue::new(&canonical);
        let watcher = RootWatcher::start(&dirty)?;
        let generation = ScanGeneration::new(0, CancellationToken::new());
        Ok(Self {
            root_id,
            root: canonical,
            state: Mutex::new(TrackerState::new(generation)),
            operation: Mutex::new(()),
            rules: IndexingRules::default(),
            inventory_dirty: Mutex::new(DirtyBatch::default()),
            dirty,
            _watcher: watcher,
        })
    }

    /// Возвращает identity корня во всех создаваемых `FileId`.
    pub const fn root_id(&self) -> RootId {
        self.root_id
    }

    /// Включает учёт .gitignore и пропуск артефактов. Инвентарь не меняется.
    pub const fn set_skip_gitignore(&mut self, enabled: bool) {
        self.rules.respect_gitignore = enabled;
    }

    /// Устанавливает оба правила до следующего полного обхода.
    pub fn set_indexing(&mut self, rules: IndexingRules) {
        self.rules = rules;
    }

    /// Возвращает текущие правила корня.
    pub const fn indexing(&self) -> &IndexingRules {
        &self.rules
    }

    /// Возвращает канонизированный абсолютный путь корня.
    pub fn root_path(&self) -> &Path {
        &self.root
    }

    /// Запускает новое поколение и отменяет предыдущее.
    ///
    /// # Errors
    ///
    /// Возвращает [`SourceError::GenerationExhausted`] после `u64::MAX`.
    pub fn start_scan(&self) -> Result<ScanGeneration, SourceError> {
        self.start_scan_with_token(CancellationToken::new())
    }

    /// Связывает поколение с отменой внешней операции до начала чтения.
    ///
    /// # Errors
    /// Возвращает [`SourceError::GenerationExhausted`] после `u64::MAX`.
    pub fn start_scan_with_token(
        &self,
        token: CancellationToken,
    ) -> Result<ScanGeneration, SourceError> {
        let mut state = self.state.lock();
        let next = state
            .generation
            .id()
            .checked_add(1)
            .ok_or(SourceError::GenerationExhausted)?;
        state.generation.cancel();
        let generation = ScanGeneration::new(next, token);
        state.generation = generation.clone();
        drop(state);
        Ok(generation)
    }

    /// Выполняет атомарный scan и затем сверяет накопленные watcher events.
    ///
    /// # Errors
    ///
    /// Возвращает filesystem, ignore, cancellation или stale-generation ошибку.
    pub fn scan(&self, generation: &ScanGeneration) -> Result<Vec<SourceChange>, SourceError> {
        let _operation = self.operation.lock();
        let mut changes = self.full_scan_locked(generation, None)?;
        changes.extend(self.reconcile_dirty_locked(generation)?);
        Ok(changes)
    }

    /// При смене правил повторно использует файлы с неизменными размером и временем записи.
    /// Пути из очереди watcher всегда сверяет по содержимому.
    ///
    /// # Errors
    /// Возвращает ошибку чтения, отмены или устаревшего поколения.
    pub fn reindex(
        &self,
        generation: &ScanGeneration,
        previous: &SourceSnapshot,
    ) -> Result<Vec<SourceChange>, SourceError> {
        let _operation = self.operation.lock();
        let mut changes = self.full_scan_locked(generation, Some(previous))?;
        changes.extend(self.reconcile_dirty_locked(generation)?);
        Ok(changes)
    }

    /// После прерванной сверки сравнивает диск с последним принятым набором файлов.
    ///
    /// # Errors
    /// Возвращает ошибку чтения, отмены или устаревшего поколения.
    pub fn recover(
        &self,
        generation: &ScanGeneration,
        previous: &SourceSnapshot,
    ) -> Result<Vec<SourceChange>, SourceError> {
        let _operation = self.operation.lock();
        self.ensure_current(generation)?;
        self.full_scan_locked(generation, None)?;
        self.reconcile_dirty_locked(generation)?;
        let state = self.state.lock();
        Self::ensure_state(&state, generation)?;
        let empty = std::collections::BTreeMap::new();
        let baseline = previous.root_files(self.root_id).unwrap_or(&empty);
        Ok(state::changes_between(baseline, &state.files))
    }

    /// Ожидает первое watcher-изменение без таймера или polling.
    pub async fn wait_for_changes(&self) {
        self.dirty.wait().await;
    }

    /// Применяет все накопленные dirty paths через общий watcher pipeline.
    ///
    /// # Errors
    ///
    /// Возвращает watcher, filesystem, ignore или cancellation ошибку.
    pub fn reconcile_dirty(&self) -> Result<Vec<SourceChange>, SourceError> {
        let generation = self.current_generation();
        let _operation = self.operation.lock();
        self.reconcile_dirty_locked(&generation)
    }

    /// Сверяет указанные пути с диском; этот вход использует и watcher.
    ///
    /// # Errors
    ///
    /// Возвращает filesystem, ignore, cancellation или stale-generation ошибку.
    pub fn reconcile_paths(
        &self,
        paths: &[RelativePath],
    ) -> Result<Vec<SourceChange>, SourceError> {
        let generation = self.current_generation();
        let _operation = self.operation.lock();
        let batch = DirtyBatch {
            paths: paths.iter().cloned().collect(),
            rescan_required: false,
        };
        let mut changes = self.reconcile_batch_locked(&generation, batch)?;
        changes.extend(self.reconcile_dirty_locked(&generation)?);
        Ok(changes)
    }

    /// Создаёт согласованную owned-копию текущего snapshot.
    pub fn snapshot(&self) -> SourceSnapshot {
        SourceSnapshot::from_files(self.root_id, self.state.lock().files.clone())
    }

    fn current_generation(&self) -> ScanGeneration {
        self.state.lock().generation.clone()
    }

    fn ensure_current(&self, generation: &ScanGeneration) -> Result<(), SourceError> {
        Self::ensure_state(&self.state.lock(), generation)
    }

    fn ensure_state(state: &TrackerState, generation: &ScanGeneration) -> Result<(), SourceError> {
        let current = state.generation.id();
        if generation.id() != current {
            return Err(SourceError::StaleGeneration {
                generation: generation.id(),
                current,
            });
        }
        check_cancelled(generation)
    }

    fn full_scan_locked(
        &self,
        generation: &ScanGeneration,
        previous: Option<&SourceSnapshot>,
    ) -> Result<Vec<SourceChange>, SourceError> {
        self.ensure_current(generation)?;
        self.inventory_dirty.lock().rescan_required = true;
        let context = scan::ScanContext::new(self, generation, self.rules.respect_gitignore);
        let files = scan::scan(&context, &self.root, previous)?;
        let mut state = self.state.lock();
        Self::ensure_state(&state, generation)?;
        Ok(replace_files(&mut state.files, files))
    }

    fn reconcile_dirty_locked(
        &self,
        generation: &ScanGeneration,
    ) -> Result<Vec<SourceChange>, SourceError> {
        let mut changes = Vec::new();
        loop {
            self.ensure_current(generation)?;
            let batch = self.dirty.drain()?;
            if batch.paths.is_empty() && !batch.rescan_required {
                return Ok(changes);
            }
            changes.extend(self.reconcile_batch_locked(generation, batch)?);
        }
    }

    fn reconcile_batch_locked(
        &self,
        generation: &ScanGeneration,
        batch: DirtyBatch,
    ) -> Result<Vec<SourceChange>, SourceError> {
        let mut changes = Vec::new();
        if batch.rescan_required {
            return self.full_scan_locked(generation, None);
        }
        let paths: Vec<_> = batch.paths.into_iter().collect();
        changes.extend(self.reconcile_paths_locked(generation, &paths)?);
        Ok(changes)
    }

    fn reconcile_paths_locked(
        &self,
        generation: &ScanGeneration,
        paths: &[RelativePath],
    ) -> Result<Vec<SourceChange>, SourceError> {
        if paths.iter().any(is_ignore_file) {
            return self.full_scan_locked(generation, None);
        }
        let unique: BTreeSet<_> = paths.iter().cloned().collect();
        self.inventory_dirty
            .lock()
            .paths
            .extend(unique.iter().cloned());
        let mut context = ReconcileContext {
            scan: scan::ScanContext::new(self, generation, self.rules.respect_gitignore),
            matcher: scan::ignore_matcher(&self.root, self.rules.respect_gitignore),
        };
        let mut changes = Vec::new();
        for relative in unique {
            changes.extend(self.reconcile_path_locked(&mut context, &relative)?);
        }
        Ok(changes)
    }

    fn reconcile_path_locked(
        &self,
        context: &mut ReconcileContext<'_>,
        relative: &RelativePath,
    ) -> Result<Vec<SourceChange>, SourceError> {
        self.ensure_current(context.scan.generation())?;
        let Some((absolute, metadata)) = self.included_metadata(relative)? else {
            return Ok(remove_scope(&mut self.state.lock(), relative));
        };
        let path = Path::new(relative.as_str());
        if self.rules.respect_gitignore && IndexingRules::is_artifact(path, metadata.is_dir()) {
            return Ok(remove_scope(&mut self.state.lock(), relative));
        }
        let (ignore_match, error) = context.matcher.matched_with_errors(path, metadata.is_dir());
        if let Some(error) = error {
            return Err(SourceError::Ignore(error));
        }
        if ignore_match.is_ignore() {
            return Ok(remove_scope(&mut self.state.lock(), relative));
        }
        if metadata.is_dir() {
            let files = scan::scan(&context.scan, &absolute, None)?;
            return Ok(apply_directory(&mut self.state.lock(), relative, files));
        }
        self.reconcile_file_locked(context, relative)
    }

    fn included_metadata(
        &self,
        relative: &RelativePath,
    ) -> Result<Option<(PathBuf, fs::Metadata)>, SourceError> {
        let path = Path::new(relative.as_str());
        // Для исключённого предка тип конечного пути не нужен.
        if scan::is_git_metadata(relative) || self.rules.excludes(path, false) {
            return Ok(None);
        }
        let absolute = relative.resolve(&self.root);
        let Some(metadata) = local_metadata(&absolute)? else {
            return Ok(None);
        };
        if metadata.is_dir() && self.rules.excludes_directory(path) {
            return Ok(None);
        }
        Ok(Some((absolute, metadata)))
    }

    fn reconcile_file_locked(
        &self,
        context: &ReconcileContext<'_>,
        relative: &RelativePath,
    ) -> Result<Vec<SourceChange>, SourceError> {
        let file = scan::read_file(&context.scan, relative)?;
        let mut state = self.state.lock();
        Ok(match file {
            Some(file) => apply_file(&mut state, file),
            None => remove_scope(&mut state, relative),
        })
    }
}

// Не читаем даже ignore-файлы за предком-симлинком точечного события.
fn local_metadata(path: &Path) -> Result<Option<fs::Metadata>, SourceError> {
    let Some(metadata) = optional_metadata(path)? else {
        return Ok(None);
    };
    if metadata.is_symlink() || fs::canonicalize(path).ok().as_deref() != Some(path) {
        return Ok(None);
    }
    Ok(Some(metadata))
}

fn optional_metadata(path: &Path) -> Result<Option<fs::Metadata>, SourceError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(SourceError::Metadata {
            path: path.to_path_buf(),
            source,
        }),
    }
}
