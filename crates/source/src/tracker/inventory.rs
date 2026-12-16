use std::{collections::BTreeMap, path::Path, sync::Arc};

use codeview_model::FileId;

use super::{DirtyBatch, SourceTracker, local_metadata, scan};
use crate::SourceError;

impl SourceTracker {
    /// Сверяет размеры и пути независимо от чтения исходников. Прогресс выдаётся
    /// пакетами; неполный или отменённый обход не заменяет согласованный инвентарь.
    ///
    /// # Errors
    /// Возвращает ошибку filesystem, ignore или отмены поколения.
    pub fn refresh_inventory(
        &self,
        previous: &Arc<BTreeMap<FileId, u64>>,
        mut progress: impl FnMut(usize),
    ) -> Result<Arc<BTreeMap<FileId, u64>>, SourceError> {
        let mut dirty = self.inventory_dirty.lock();
        if !dirty.rescan_required && dirty.paths.is_empty() {
            return Ok(Arc::clone(previous));
        }
        let generation = self.current_generation();
        let context = scan::ScanContext::new(self, &generation, false);
        let mut next = if dirty.rescan_required {
            BTreeMap::new()
        } else {
            previous.as_ref().clone()
        };
        let mut count = 0_usize;
        let mut enumerate = |scope: &Path, next: &mut BTreeMap<FileId, u64>| {
            let mut since_progress = 0_u16;
            scan::visit(&context, scope, |id, _, meta| {
                next.insert(id, meta.len());
                count = count.saturating_add(1);
                since_progress = since_progress.saturating_add(1);
                if since_progress == 512 {
                    progress(count);
                    since_progress = 0;
                }
                Ok(())
            })?;
            Ok::<_, SourceError>(())
        };
        if dirty.rescan_required {
            enumerate(&self.root, &mut next)?;
        } else {
            let mut matcher = scan::ignore_matcher(&self.root, false);
            for path in &dirty.paths {
                scan::check_cancelled(&generation)?;
                let scope = Path::new(path.as_str());
                next.retain(|file, _| !Path::new(file.path().as_str()).starts_with(scope));
                let absolute = path.resolve(&self.root);
                if scan::is_git_metadata(path) || self.rules.excludes(scope) {
                    continue;
                }
                let Some(meta) = local_metadata(&absolute)? else {
                    continue;
                };
                let (decision, error) = matcher.matched_with_errors(scope, meta.is_dir());
                if let Some(error) = error {
                    return Err(SourceError::Ignore(error));
                }
                if decision.is_ignore() {
                    continue;
                }
                if meta.is_file() {
                    next.insert(FileId::new(self.root_id, path.clone()), meta.len());
                } else if meta.is_dir() {
                    enumerate(&absolute, &mut next)?;
                }
            }
        }
        scan::check_cancelled(&generation)?;
        *dirty = DirtyBatch::default();
        drop(dirty);
        Ok(if next == **previous {
            Arc::clone(previous)
        } else {
            Arc::new(next)
        })
    }
}
