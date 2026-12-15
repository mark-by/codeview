use std::collections::{HashMap, HashSet};

use codeview_graph::{FolderId, StaticGraph};
use codeview_model::{DependencyTarget, FileId};
use gpui_kit::Hsla;

/// Одна метрика для всех файлов в области линзы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LensMetric {
    /// Размер файла в байтах.
    FileSize,
    /// Число других файлов, которые зависят от данного файла.
    Incoming,
    /// Число других файлов, от которых зависит данный файл.
    Outgoing,
    /// Сумма добавленных и удалённых строк рабочего дерева относительно HEAD.
    RecentChanges,
}

/// Готовая шкала одного снимка. Не входит в проекцию графа и раскладку.
#[derive(Debug, Default)]
pub struct CanvasLens {
    values: HashMap<FileId, u64>,
    maximum: Option<(FileId, u64)>,
}

impl CanvasLens {
    /// Вычисляет значения в фоновом потоке. Область ограничивает окраску и максимум,
    /// но не отбрасывает связи с файлами за её пределами.
    pub fn prepare(
        graph: &StaticGraph,
        (metric, scope): (LensMetric, Option<&FolderId>),
        changed_lines: impl Fn(&FileId) -> Option<u64>,
    ) -> Self {
        let mut lens = Self::default();
        let mut neighbours = HashSet::new();
        for (file, data) in graph.files() {
            if scope.is_some_and(|folder| !contains(folder, file)) {
                continue;
            }
            let value = match metric {
                LensMetric::FileSize => data.size().get(),
                LensMetric::RecentChanges => {
                    let Some(count) = changed_lines(file) else {
                        continue;
                    };
                    count
                }
                LensMetric::Incoming | LensMetric::Outgoing => {
                    neighbours.clear();
                    if metric == LensMetric::Incoming {
                        neighbours
                            .extend(graph.dependents(file).map(codeview_graph::EdgeId::source));
                    } else {
                        for edge in data.edges().values() {
                            if let DependencyTarget::Resolved(target) = edge.target()
                                && graph.files().contains_key(target)
                            {
                                neighbours.insert(target);
                            }
                        }
                    }
                    neighbours.remove(file);
                    u64::try_from(neighbours.len()).unwrap_or(u64::MAX)
                }
            };
            if lens.maximum.as_ref().is_none_or(|(_, max)| value > *max) {
                lens.maximum = Some((file.clone(), value));
            }
            lens.values.insert(file.clone(), value);
        }
        lens
    }

    /// При равных значениях возвращает первый файл в порядке графа.
    pub fn maximum(&self) -> Option<(&FileId, u64)> {
        self.maximum.as_ref().map(|(file, max)| (file, *max))
    }

    /// Цвета данных кадра 30 от нуля до максимума. Легенда и файлы используют одну шкалу.
    pub fn scale() -> &'static [Hsla; 6] {
        static SCALE: std::sync::LazyLock<[Hsla; 6]> = std::sync::LazyLock::new(|| {
            [
                0x0036_3b41,
                0x0048_5b5d,
                0x0047_7772,
                0x0040_9789,
                0x0053_c7ae,
                0x0076_e2c4,
            ]
            .map(|value| gpui_kit::rgb(value).into())
        });
        &SCALE
    }

    pub(crate) fn colour(&self, file: &FileId) -> Option<Hsla> {
        let value = *self.values.get(file)?;
        let (_, max) = self.maximum()?;
        let scale = Self::scale();
        let steps = u128::try_from(scale.len().checked_sub(1)?).ok()?;
        let level = u128::from(value)
            .checked_mul(steps)?
            .div_ceil(u128::from(max.max(1)));
        scale.get(usize::try_from(level).ok()?).copied()
    }
}

fn contains(folder: &FolderId, file: &FileId) -> bool {
    folder.root() == file.root()
        && file
            .path()
            .as_str()
            .strip_prefix(folder.path().as_str())
            .is_some_and(|suffix| suffix.starts_with('/'))
}

#[cfg(test)]
mod tests;
