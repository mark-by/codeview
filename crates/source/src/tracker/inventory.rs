use std::{collections::BTreeMap, path::Path, sync::Arc};

use codeview_model::FileId;

use super::{SourceTracker, local_metadata, scan};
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
            return Ok(previous.clone());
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
            let mut batch = Vec::with_capacity(512);
            scan::visit(&context, scope, |id, _, meta| {
                batch.push((id, meta.len()));
                count = count.saturating_add(1);
                if batch.len() == 512 {
                    next.extend(batch.drain(..));
                    progress(count);
                }
                Ok(())
            })?;
            next.extend(batch);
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
                let (matched, error) = matcher.matched_with_errors(scope, meta.is_dir());
                if let Some(error) = error {
                    return Err(SourceError::Ignore(error));
                }
                if matched.is_ignore() {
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
        *dirty = Default::default();
        Ok(if next == **previous {
            previous.clone()
        } else {
            Arc::new(next)
        })
    }
}
